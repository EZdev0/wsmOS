//! Local, dependency-free pages rendered by the Aurora Rust document engine.

use alloc::format;
use alloc::string::{String, ToString};

/// The one page surface shared by built-in pages and app windows. Cream paper,
/// ink text, lime link highlights, and no dark editor chrome.
pub const PAGE_CSS: &str = r#"
body{background:#f6f7f4;color:#1b241e;padding:20px 24px;font-size:16px}
h1{color:#1b241e;font-size:1.5em;font-weight:400;margin:0 0 12px 0}
h2{color:#1b241e;font-size:1.08em;font-weight:400;margin:18px 0 6px 0}
p{margin:8px 0;line-height:1.45}
a{color:#5f841f;text-decoration:underline;border-bottom:2px solid #c9f57a}
.dim{color:#727a70}
.ok{color:#3f5a1b}
.big{font-size:24px;color:#3f5a1b}
.hero{background:#eef0e8;padding:18px 20px;margin:0 0 12px 0;border-radius:14px}
.card{background:#eef0e8;padding:12px 14px;margin:10px 0;border-radius:14px}
pre{background:#ecefe5;color:#1b241e;padding:12px;white-space:pre-wrap}
code{color:#3f5a1b}
table{border-collapse:collapse;margin:8px 0}
td,th{border:1px solid #d7dccf;padding:6px 9px;text-align:left}
th{color:#3f5a1b;background:#e9ece3}
.box{background:#eef0e8;border:3px solid #b9cfa0;padding:10px;margin:12px 0}
.center{text-align:center}
.right{text-align:right}
.narrow{width:50%;margin:0 auto;background:#e9ece3;padding:8px}
#special{color:#3f5a1b;font-weight:bold}
ul.plain{list-style:none;padding-left:0}
"#;

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><title>{}</title><style>{}</style></head><body>{}</body></html>",
        title, PAGE_CSS, body
    )
}

pub fn home() -> String {
    page(
        "wsmOS Aurora",
        r#"<div class="hero"><h1>wsmOS / Aurora</h1><p>A Rust-first, experimental x86_64 operating system with its own software renderer.</p></div>
<h2>Welcome to the desktop</h2>
<div class="card"><p>The kernel, framebuffer compositor, document parser, CSS cascade, layout engine, and pixel painter are written in Rust. No JavaScript is part of the operating system.</p>
<p class="ok">Boot state: online. Use F1-F6 to switch workspaces; press 3 for the live terminal, type a command, and press Enter.</p></div>
<h2>Workspaces</h2>
<table><tr><th>Key</th><th>Workspace</th><th>What it shows</th></tr>
<tr><td>F1 / 1</td><td>Overview</td><td>Welcome and system orientation</td></tr>
<tr><td>F2 / 2</td><td>Browser</td><td>Offline home page rendered by Aurora</td></tr>
<tr><td>F3 / 3</td><td>Terminal</td><td>Live graphical shell: type commands, read output</td></tr>
<tr><td>F4 / 4</td><td>Files</td><td>Current in-memory VFS root</td></tr>
<tr><td>F5 / 5</td><td>Monitor</td><td>Kernel threads, ticks, memory, and display status</td></tr>
<tr><td>F6 / 6</td><td>Render Lab</td><td>HTML, CSS, lists, tables, text wrapping, and paint test</td></tr></table>
<h2>Next steps</h2>
<div class="card"><p>This is an early, real bare-metal kernel, not a Linux distribution or a production-safe daily OS. Network drivers, persistent storage, process isolation, and mouse input remain planned work.</p>
<p class="dim">The browser engine currently renders local and built-in documents. The WASM target exposes the same Rust core through a small C ABI.</p></div>"#,
    )
}

pub fn features() -> String {
    page(
        "Aurora Render Lab",
        r#"<h1>Renderer verification</h1>
<p>Inline formatting: <b>bold</b>, <i>italic</i>, <u>underline</u>, <s>strike-through</s> and a <a href="about:home">local link</a>.</p>
<div class="box">A bounded box with background, border and padding. Long text wraps in the Rust layout engine and remains clipped to the framebuffer viewport.</div>
<p class="center">Centered text</p>
<p class="right">Right aligned text</p>
<div class="narrow">A 50 percent width block with automatic margins.</div>
<p id="special">Selected by id: green and bold.</p>
<h2>Lists</h2>
<ul><li>Unordered one</li><li>Unordered two<ul><li>Nested item</li></ul></li></ul>
<ol><li>First</li><li>Second</li><li>Third</li></ol>
<h2>Table layout</h2>
<table border="1"><tr><th>Module</th><th>Role</th><th>Language</th></tr>
<tr><td>aurora</td><td>HTML, CSS, VFS, shell, renderer</td><td>Rust no_std</td></tr>
<tr><td>aurora-kernel</td><td>Boot, interrupts, framebuffer</td><td>Rust + x86_64 assembly</td></tr></table>
<h2>Preformatted text</h2>
<pre>fn main() {
    println!("hello, aurora");
}</pre>
<p>Entities: &lt;tag&gt; &amp; &copy; 2026 &mdash; rendered as text.</p>"#,
    )
}

pub fn kernel() -> String {
    page(
        "Aurora Kernel Notes",
        r#"<h1>Kernel architecture</h1>
<table border="1">
<tr><th>Layer</th><th>Current implementation</th></tr>
<tr><td>Boot</td><td>Multiboot 1 header, x86_64 long-mode transition</td></tr>
<tr><td>Kernel</td><td>Rust no_std, IDT, legacy PIC/PIT, serial, keyboard IRQ, Bochs VBE</td></tr>
<tr><td>Scheduler</td><td>Ring-0 kernel threads with timer-driven context switches</td></tr>
<tr><td>Memory</td><td>Bootstrap identity map, bitmap frame model, fixed kernel heap</td></tr>
<tr><td>Renderer</td><td>Rust software compositor plus HTML/CSS document rasterizer</td></tr>
<tr><td>Storage</td><td>In-memory VFS; no persistent block driver yet</td></tr>
</table>
<h2>Console commands</h2>
<pre>help
ls /
cat /etc/os-release
ps
free
kinfo
poweroff</pre>
<p>The desktop terminal and the COM1 serial console both run this Rust shell. Press F3, type a command, and press Enter; Esc returns to Overview.</p>
<p><a href="about:home">Return to the desktop overview</a></p>"#,
    )
}

pub fn terminal() -> String {
    page(
        "Aurora Terminal",
        r#"<h1>Aurora shell</h1>
<p>The live terminal is in the desktop (F3). The same shell is also available over COM1; in QEMU, connect the serial port with <code>-serial stdio</code>.</p>
<pre>help
pwd
ls /
cat /etc/os-release
mkdir /tmp/demo
write /tmp/demo/hello.txt "Hello from Rust"
cat /tmp/demo/hello.txt
ps
kinfo</pre>
<p>Esc leaves the terminal. F1-F6 switch workspaces, and the number row works while the terminal is not focused. The shell does not execute host commands.</p>"#,
    )
}

pub fn files() -> String {
    page(
        "Aurora Files",
        r#"<h1>Virtual filesystem</h1>
<p class="dim">The table below is generated from the kernel's current in-memory VFS.</p>
<table border="1"><tr><th>Name</th><th>Kind</th><th>Bytes</th></tr></table>"#,
    )
}

/// A minimal page for kernel-side app surfaces that have no live data.
pub fn app(title: &str, heading: &str, body: &str) -> String {
    page(
        title,
        &format!(
            "<h1>{}</h1><p>{}</p><p><a href=\"about:home\">System overview</a></p>",
            heading, body
        ),
    )
}

/// Browser start page. It links to the bundled local site first, so a real
/// styled page works with no network, and names one remote page for the host
/// fetch path.
pub fn browser_start() -> String {
    page(
        "Horizon Browser",
        r#"<div class="hero"><h1>Horizon Browser</h1><p>A real page renderer: HTML, CSS, images, history, and a host fetch path. No JavaScript runs.</p></div>
<h2>Local site</h2>
<div class="card"><p><a href="site/index.html">Tideglass Studio</a> - three linked pages, one shared stylesheet, images, a table, and a hover state.</p>
<p><a href="site/page-two.html">Field Notes</a> - the readings table and a bulleted log.</p>
<p><a href="site/image-test.html">Image formats</a> - BMP, PNG, JPEG, and a CSS image fetch.</p></div>
<h2>Network</h2>
<div class="card"><p><a href="https://example.com/">example.com</a> - a public page fetched by the browser host.</p>
<p class="dim">Cross-origin pages load only when the server allows CORS. A blocked page shows a reason, never a blank window.</p></div>
<h2>Address bar</h2>
<div class="card"><p>Type an http or https address, or a local path such as <code>site/index.html</code>. Enter loads it. Ctrl+L returns to the address bar.</p></div>"#,
    )
}

/// Honest page for a document that needs JavaScript, including YouTube. The
/// two actions are real: retry the fetch, or hand the address to the host's
/// real browser.
pub fn browser_blocked(url: &str, reason: &str) -> String {
    page(
        "This page needs JavaScript",
        &format!(
            "<h1>This page needs JavaScript</h1>\
             <div class=\"card\"><p><b>{}</b></p><p class=\"dim\">{}</p></div>\
             <p><b>What you can do</b></p>\
             <p><a href=\"file:action/browser/external\">Open in your browser</a> &nbsp; <a href=\"file:action/browser/retry\">Try again</a></p>\
             <p class=\"dim\">Opening the page leaves wsmOS and uses this computer's real browser, where JavaScript and video playback work. wsmOS itself does not execute page scripts or play YouTube video.</p>",
            html_escape(reason),
            html_escape(url)
        ),
    )
}

/// Honest failure page for a fetch that the host could not complete.
pub fn browser_error(url: &str, reason: &str) -> String {
    page(
        "This page could not be loaded",
        &format!(
            "<h1>This page could not be loaded</h1>\
             <div class=\"card\"><p><b>This page could not be loaded: {}</b></p><p class=\"dim\">{}</p></div>\
             <p><a href=\"file:action/browser/retry\">Retry</a> &nbsp; <a href=\"file:action/browser/start\">Browser start page</a></p>\
             <p class=\"dim\">The page was not shown because the host did not return a usable document. Check the address, the network, or the server's CORS policy.</p>",
            html_escape(reason),
            html_escape(url)
        ),
    )
}

fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

pub fn builtin(name: &str) -> Option<String> {
    let normalized = name.trim().to_ascii_lowercase();
    let normalized = normalized.strip_prefix("about:").unwrap_or(&normalized);
    match normalized {
        "home" | "" => Some(home()),
        "features" | "test" => Some(features()),
        "kernel" => Some(kernel()),
        "terminal" => Some(terminal()),
        "files" => Some(files()),
        "blank" => Some("<html><body></body></html>".to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::Page;
    use crate::layout::Item;
    use crate::ui_text::{DISPLAY_KIND, HEAD_KIND, MONO};

    /// The exact Editor, Settings, and Calculator bodies the kernel passes to
    /// `pages::app`. Keep this table in step with `workspace_html` in
    /// `os/crates/aurora-kernel/src/main.rs`.
    const KERNEL_APP_PAGES: [(&str, &str); 3] = [
        (
            "Editor",
            "The browser desktop runs the full editor. In the kernel, use the Terminal to read and write VFS files.",
        ),
        (
            "Settings",
            "T cycles the accent, Y the wallpaper, and M pauses motion. The browser desktop also shows clickable rows.",
        ),
        (
            "Calculator",
            "The kernel calculator is the shell command: calc (2+3)*4.",
        ),
    ];

    #[test]
    fn pages_exist() {
        assert!(builtin("about:home").unwrap().contains("wsmOS / Aurora"));
        assert!(builtin("about:features").is_some());
        assert!(builtin("about:kernel").is_some());
        assert!(builtin("about:terminal").is_some());
        assert!(builtin("about:files").is_some());
        assert!(builtin("about:nope").is_none());
    }

    #[test]
    fn kernel_page_set_stays_cream_and_sans() {
        let mut pages = alloc::vec![
            (String::from("Overview"), home()),
            (String::from("Render Lab"), features()),
        ];
        for (title, body) in KERNEL_APP_PAGES {
            pages.push((String::from(title), app(title, title, body)));
        }

        for (title, html) in pages {
            assert!(
                html.contains("#f6f7f4"),
                "{title}: page lost the shared cream token"
            );
            let url = format!("aurora://{}", title.to_ascii_lowercase());
            let mut page = Page::new(&url, &html);
            page.relayout(680);
            assert_eq!(
                page.background(),
                0xf6f7f4,
                "{title}: body background is not cream"
            );

            let mut texts = 0;
            let mut sans_heading = false;
            for item in page.layout().items.iter() {
                if let Item::Text { text, font, .. } = item {
                    texts += 1;
                    assert_ne!(
                        *font, MONO,
                        "{title}: raster font reached the document text {text:?}"
                    );
                    sans_heading |= *font == HEAD_KIND || *font == DISPLAY_KIND;
                }
            }
            assert!(texts > 0, "{title}: page laid out no text");
            assert!(
                sans_heading,
                "{title}: heading is not a sans HEAD or DISPLAY face"
            );
        }
    }

    #[test]
    fn terminal_url_keeps_the_raster_face() {
        // The mono guard above must fail for the terminal, or it proves nothing.
        let html = terminal();
        assert!(html.contains("<pre>"), "terminal page lost its pre block");
        let mut page = Page::new("aurora://terminal", &html);
        page.relayout(680);
        let mono = page
            .layout()
            .items
            .iter()
            .filter(|item| matches!(item, Item::Text { font, .. } if *font == MONO))
            .count();
        assert!(
            mono > 0,
            "terminal page did not use the 8x8 raster face, so the sans guard is vacuous"
        );
    }

    #[test]
    fn every_builtin_page_uses_the_cream_surface() {
        for name in [
            "about:home",
            "about:features",
            "about:kernel",
            "about:terminal",
            "about:files",
        ] {
            let html = builtin(name).unwrap();
            assert!(html.contains("#f6f7f4"), "{name} is not cream");
            assert!(!html.contains("#0b1020"), "{name} still has navy");
            assert!(!html.contains("#101627"), "{name} still has navy");
            assert!(
                html.contains("border-bottom:2px solid #c9f57a"),
                "{name} does not carry the link accent"
            );
        }
    }
}
