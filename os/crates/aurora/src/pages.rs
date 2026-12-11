//! Local, dependency-free pages rendered by the Aurora Rust document engine.

use alloc::string::{String, ToString};

pub const HOME: &str = r##"<!doctype html>
<html><head><title>wsmOS Aurora</title>
<style>
body { background: #0b1020; color: #dfe7ff; margin: 0; padding: 18px 24px; }
.hero { background: #15213d; padding: 18px 22px; border-bottom: 3px solid #59d9e8; }
.hero h1 { color: #ffffff; margin: 0 0 6px 0; font-size: 30px; }
.hero p { color: #aebcdf; margin: 0; }
h2 { color: #59d9e8; font-size: 21px; margin: 18px 0 8px 0; }
.card { background: #131d33; border: 1px solid #31405b; padding: 10px 14px; margin: 10px 0; }
td, th { border: 1px solid #31405b; padding: 8px 10px; }
th { background: #192643; color: #59d9e8; }
a { color: #f4c96b; }
code { color: #ff9acb; }
.ok { color: #71e6b1; }
.dim { color: #9cadc9; }
</style></head>
<body>
<div class="hero"><h1>wsmOS / Aurora</h1><p>A Rust-first, experimental x86_64 operating system with its own software renderer.</p></div>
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
<p class="dim">The browser engine currently renders local and built-in documents. The WASM target exposes the same Rust core through a small C ABI.</p></div>
</body></html>"##;

pub const FEATURES: &str = r##"<!doctype html>
<html><head><title>Aurora Render Lab</title>
<style>
body { font-size: 16px; background: #101627; color: #e7edfa; padding: 16px 24px; }
h1 { color: #ff9acb; border-bottom: 2px solid #ff9acb; }
.box { background: #1d2a45; border: 3px solid #536dfe; padding: 10px; margin: 12px 0; }
.center { text-align: center; }
.right { text-align: right; }
.narrow { width: 50%; margin: 0 auto; background: #26324b; padding: 8px; }
#special { color: #71e6b1; font-weight: bold; }
ul.plain { list-style: none; padding-left: 0; }
td, th { border: 1px solid #64748b; padding: 4px 8px; }
th { background: #202d48; color: #f4c96b; }
a { color: #59d9e8; }
pre { background: #0b1220; color: #71e6b1; padding: 8px; }
</style></head>
<body>
<h1>Renderer verification</h1>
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
<p>Entities: &lt;tag&gt; &amp; &copy; 2026 &mdash; rendered as text.</p>
</body></html>"##;

pub const KERNEL: &str = r##"<!doctype html>
<html><head><title>Aurora Kernel Notes</title>
<style>
body { background: #101627; color: #dfe7ff; padding: 16px 24px; }
h1 { color: #59d9e8; }
th { background: #1b2942; color: #f4c96b; }
td, th { padding: 5px 8px; border: 1px solid #3b4964; }
pre { background: #0b1220; color: #71e6b1; padding: 8px; }
a { color: #59d9e8; }
</style></head>
<body>
<h1>Kernel architecture</h1>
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
<p><a href="about:home">Return to the desktop overview</a></p>
</body></html>"##;

pub const TERMINAL: &str = r##"<!doctype html>
<html><head><title>Aurora Terminal</title>
<style>
body { background: #0b1220; color: #dfe7ff; padding: 18px 24px; }
h1 { color: #71e6b1; }
pre { background: #101a2b; color: #b8f3d4; padding: 12px; border: 1px solid #31405b; }
code { color: #59d9e8; }
p { color: #aebcdf; }
</style></head>
<body>
<h1>Aurora shell</h1>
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
<p>Esc leaves the terminal. F1-F6 switch workspaces, and the number row works while the terminal is not focused. The shell does not execute host commands.</p>
</body></html>"##;

pub const FILES: &str = r##"<!doctype html>
<html><head><title>Aurora Files</title>
<style>
body { background: #101627; color: #dfe7ff; padding: 18px 24px; }
h1 { color: #ff9acb; }
td, th { border: 1px solid #3b4964; padding: 6px 10px; }
th { background: #1b2942; color: #59d9e8; }
.dim { color: #9cadc9; }
</style></head>
<body><h1>Virtual filesystem</h1>
<p class="dim">The table below is generated from the kernel's current in-memory VFS.</p>
<table border="1"><tr><th>Name</th><th>Kind</th><th>Bytes</th></tr></table>
</body></html>"##;

pub fn builtin(name: &str) -> Option<String> {
    let normalized = name.trim().to_ascii_lowercase();
    let normalized = normalized.strip_prefix("about:").unwrap_or(&normalized);
    match normalized {
        "home" | "" => Some(HOME.to_string()),
        "features" | "test" => Some(FEATURES.to_string()),
        "kernel" => Some(KERNEL.to_string()),
        "terminal" => Some(TERMINAL.to_string()),
        "files" => Some(FILES.to_string()),
        "blank" => Some("<html><body></body></html>".to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_exist() {
        assert!(builtin("about:home").unwrap().contains("wsmOS / Aurora"));
        assert!(builtin("about:features").is_some());
        assert!(builtin("about:kernel").is_some());
        assert!(builtin("about:terminal").is_some());
        assert!(builtin("about:files").is_some());
        assert!(builtin("about:nope").is_none());
    }
}
