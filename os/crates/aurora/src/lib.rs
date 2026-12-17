//! # Aurora core
//!
//! A `no_std` (+ `alloc`) operating-system core shared by two targets:
//!
//! * `x86_64-unknown-none` – the bare-metal kernel (`crates/aurora-kernel`)
//! * `wasm32-unknown-unknown` – a host-neutral C ABI module (`crates/aurora-wasm`)
//!
//! The WebAssembly build contains Rust code only; this repository does not ship
//! a JavaScript desktop or browser host. Hardware and WebAssembly host access
//! are explicit boundaries rather than hidden parts of the core.
//!
//! It contains:
//!
//! | module     | purpose                                                        |
//! |------------|----------------------------------------------------------------|
//! | `url`      | RFC 3986-style URL parser and relative reference resolver      |
//! | `http`     | HTTP/1.1 request builder and response parser (chunked, etc.)   |
//! | `html`     | forgiving HTML tokenizer + tree builder (arena DOM)            |
//! | `image`    | BMP decoding and clipped nearest-neighbour image scaling      |
//! | `css`      | CSS parser, selectors, specificity                             |
//! | `style`    | cascade + computed style + user-agent stylesheet               |
//! | `layout`   | block / inline / list / table layout engine                    |
//! | `raster`   | software rasterizer (XRGB framebuffer)                         |
//! | `font`     | 8x8 bitmap font access for documents and the terminal          |
//! | `ui_font`  | generated anti-aliased atlas for the shell chrome              |
//! | `ui_text`  | proportional shell text measurement and blending               |
//! | `input`    | PS/2 set-1 keyboard decoder (shift, ctrl, alt, extended keys)  |
//! | `terminal` | bounded scrollback, line editor, history recall, local page    |
//! | `wm`       | window stack, focus, minimize, maximize, keyboard move/resize  |
//! | `apps`     | application manifest and launcher filtering                    |
//! | `theme`    | accent, wallpaper, and motion settings                         |
//! | `browser`  | page model, history, hit-testing, built-in `about:` pages      |
//! | `vfs`      | in-memory virtual file system with (de)serialisation           |
//! | `sched`    | preemptive priority round-robin scheduler model                |
//! | `mem`      | bitmap physical frame allocator                                |
//! | `shell`    | the `Os` object and its command interpreter                    |
// The WebAssembly build links the JavaScript sandbox, which needs `std`.
#![cfg_attr(all(not(test), not(feature = "script")), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod apps;
pub mod browser;
pub mod css;
pub mod desktop;
pub mod desktop_session;
pub mod font;
pub mod html;
pub mod http;
pub mod image;
pub mod input;
#[cfg(feature = "script")]
pub mod js;
pub mod layout;
pub mod mem;
pub mod native_apps;
pub mod pages;
pub mod raster;
pub mod sched;
pub mod shell;
pub mod style;
pub mod terminal;
pub mod theme;
pub mod ui;
pub mod ui_font;
pub mod ui_text;
pub mod url;
pub mod vfs;
pub mod wm;

/// Version string shown by `uname` and the about pages.
pub const VERSION: &str = "0.1.0";
