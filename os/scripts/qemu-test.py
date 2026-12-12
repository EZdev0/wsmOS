#!/usr/bin/env python3
"""Boot the real Aurora kernel in QEMU and verify it end to end.

Checks: boot log and viewport geometry, serial shell, scheduler (real context
switches), PS/2 keyboard IRQs, the typed graphical terminal (including shell
marker translation), document-viewport changes per workspace, and ACPI power off.
"""
import argparse
import os
import re
import select
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KERNEL = os.path.join(ROOT, "dist", "aurora-kernel.elf")
ISO = os.path.join(ROOT, "dist", "aurora.iso")
TOOLS = os.path.join(ROOT, ".tools", "root")

# Use the rootless workspace prefix when the host has no QEMU. CI installs
# qemu-system-x86 with apt, so this branch is for the workshop container.
QEMU = "qemu-system-x86_64"
QEMU_DATA_ARGS = []
local_qemu = os.path.join(TOOLS, "usr", "bin", QEMU)
# Prefer the self-contained prefix: it ships the QEMU modules that a partial
# host install can miss ("could not load module for type 'tcg-accel-ops'").
if os.path.isfile(local_qemu):
    QEMU = local_qemu
    QEMU_DATA_ARGS = ["-L", os.path.join(TOOLS, "usr", "share", "qemu")]
    os.environ["PATH"] = os.path.join(TOOLS, "usr", "bin") + os.pathsep + os.environ.get("PATH", "")
    libdirs = [
        os.path.join(TOOLS, "usr", "lib", "x86_64-linux-gnu"),
        os.path.join(TOOLS, "lib", "x86_64-linux-gnu"),
    ]
    os.environ["LD_LIBRARY_PATH"] = os.pathsep.join(libdirs + [os.environ.get("LD_LIBRARY_PATH", "")])
    os.environ["QEMU_MODULE_DIR"] = os.path.join(TOOLS, "usr", "lib", "x86_64-linux-gnu", "qemu")
# Filled from the kernel's boot log; never copied from the compositor source.
VIEWPORT = (0, 0, 0, 0)
parser = argparse.ArgumentParser(description="Boot and exercise the wsmOS Aurora kernel in QEMU")
parser.add_argument("--iso", action="store_true", help="boot dist/aurora.iso through GRUB instead of direct Multiboot loading")
parser.add_argument("--evidence-dir", help="write selected PNG evidence images to this directory")
parser.add_argument("--session-dir", help="write an ordered PNG screen session: boot, terminal, and workspaces")
parser.add_argument("--app-screenshots", help="write full-screen and document-viewport PNGs for the five kernel app pages")
args = parser.parse_args()
artifact = ISO if args.iso else KERNEL
if not os.path.isfile(artifact):
    raise SystemExit(f"missing {artifact}; build the kernel or ISO first")
tmp = tempfile.mkdtemp(prefix="wsmo-qemu-")
mon_path = os.path.join(tmp, "mon.sock")
boot_args = ["-cdrom", ISO, "-boot", "d"] if args.iso else ["-kernel", KERNEL]

qemu = subprocess.Popen(
    [QEMU, *QEMU_DATA_ARGS, *boot_args, "-m", "128", "-display", "none", "-nic", "none",
     "-serial", "stdio", "-monitor", f"unix:{mon_path},server,nowait", "-no-reboot"],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

buf = b""
def pump(timeout=0.2):
    global buf
    r, _, _ = select.select([qemu.stdout], [], [], timeout)
    if r:
        buf += os.read(qemu.stdout.fileno(), 65536)

def wait_for(text, timeout=20):
    end = time.time() + timeout
    while time.time() < end:
        pump()
        if text.encode() in buf:
            return True
    return False

def wait_for_count(text, count, timeout=20):
    end = time.time() + timeout
    while time.time() < end:
        pump()
        if buf.count(text.encode()) >= count:
            return True
    return False

def cmd(line, wait="aurora> ", timeout=10):
    global buf
    mark = len(buf)
    qemu.stdin.write(line.encode() + b"\r"); qemu.stdin.flush()
    end = time.time() + timeout
    while time.time() < end:
        pump()
        out = buf[mark:].decode(errors="replace")
        if out.count(wait) >= 1 and out.rstrip().endswith(wait.rstrip()):
            return out
    return buf[mark:].decode(errors="replace")

def monitor(text, settle=0.6):
    s = socket.socket(socket.AF_UNIX); s.connect(mon_path)
    time.sleep(0.2); s.send(text.encode() + b"\n"); time.sleep(settle); s.close()

KEYS = {" ": "spc", "\n": "ret"}

def type_text(text):
    for ch in text:
        key = KEYS.get(ch, ch.lower())
        monitor(f"sendkey {key}")

def shot(name, settle=0.6):
    p = os.path.join(tmp, name)
    monitor(f"screendump {p}", settle)
    return open(p, "rb").read()

def ppm_to_png(data):
    """Convert QEMU's binary P6 screendump to a small RGB PNG without Pillow."""
    parts = data.split(b"\n", 3)
    if len(parts) != 4 or parts[0] != b"P6":
        raise ValueError("unexpected screendump format")
    width, height = map(int, parts[1].split())
    pixels = parts[3]
    if len(pixels) < width * height * 3:
        raise ValueError("short screendump pixel data")
    raw = b"".join(b"\x00" + pixels[y * width * 3:(y + 1) * width * 3] for y in range(height))

    def chunk(kind, payload):
        return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 6))
            + chunk(b"IEND", b""))

def save_png(directory, name, data):
    if not directory:
        return
    os.makedirs(directory, exist_ok=True)
    with open(os.path.join(directory, name + ".png"), "wb") as image:
        image.write(ppm_to_png(data))

def crop_ppm(data, box):
    """Crop a binary P6 screendump to the document viewport the kernel logged."""
    parts = data.split(b"\n", 3)
    if len(parts) != 4 or parts[0] != b"P6":
        raise ValueError("unexpected screendump format")
    width, height = map(int, parts[1].split())
    pixels = parts[3]
    left, top, right, bottom = box
    left, top = max(0, left), max(0, top)
    right, bottom = min(width, right), min(height, bottom)
    if right <= left or bottom <= top:
        raise ValueError(f"empty viewport crop {box} for {width}x{height}")
    rows = b"".join(pixels[(y * width + left) * 3:(y * width + right) * 3] for y in range(top, bottom))
    return b"P6\n%d %d\n255\n" % (right - left, bottom - top) + rows

def page_metrics(data):
    """Measure cream paper coverage and mean luminance of a P6 page viewport.

    Both documented page tones count as cream paper: the body (#f6f7f4) and
    the hero/card/table tint (#eef0e8). Counting only the body tone would fail
    a card-heavy document even though no dark chrome is on screen.
    """
    parts = data.split(b"\n", 3)
    width, height = map(int, parts[1].split())
    pixels = parts[3]
    total = width * height
    paper = 0
    body = 0
    luma = 0
    for index in range(0, total * 3, 3):
        r, g, b = pixels[index], pixels[index + 1], pixels[index + 2]
        on_body = abs(r - 246) <= 8 and abs(g - 247) <= 8 and abs(b - 244) <= 8
        on_card = abs(r - 238) <= 8 and abs(g - 240) <= 8 and abs(b - 232) <= 8
        if on_body:
            body += 1
        if on_body or on_card:
            paper += 1
        luma += (r * 299 + g * 587 + b * 114) // 1000
    return paper / total, body / total, luma / total

def wait_for_new(mark, text, timeout=8):
    """Wait for a line that appears after `mark`, not one from an earlier step."""
    end = time.time() + timeout
    while time.time() < end:
        pump()
        if text.encode() in buf[mark:]:
            return True
    return False

def refresh_viewport():
    """Read the focused window's content rectangle from the kernel's log.

    The window manager cascades windows, so the crop moves when focus changes.
    The kernel prints `[ui] content=WxH+X+Y` every time that rectangle changes.
    """
    global VIEWPORT
    matches = re.findall(rb"\[ui\] content=(\d+)x(\d+)\+(\d+)\+(\d+)", buf)
    if matches:
        vw, vh, vx, vy = map(int, matches[-1])
        VIEWPORT = (vx, vy, vx + vw, vy + vh)

def screen_content(data):
    """Return only the document viewport, so backdrop animation cannot fake a UI change.

    The crop comes from the geometry the kernel logs at boot, not from a copy of
    the compositor constants in this test.
    """
    parts = data.split(b"\n", 3)
    width, _height = map(int, parts[1].split())
    pixels = parts[3]
    left, top, right, bottom = VIEWPORT
    rows = [pixels[(y * width + left) * 3:(y * width + right) * 3] for y in range(top, bottom)]
    return b"".join(rows)

passed = 0
def check(name, cond, info="", evidence=False):
    global passed
    if not cond:
        print(f"FAIL - {name} {info}")
        qemu.kill(); sys.exit(1)
    passed += 1
    print(f"ok - {name}" + (f" [{info}]" if evidence and info else ""))

try:
    # A short, real screen session. The first frames show QEMU launch and the
    # first painted desktop; later frames are captured at the terminal and the
    # workspace checks. Every frame is the actual QEMU VGA framebuffer.
    if args.session_dir:
        for index, delay in enumerate((0.0, 0.8, 0.8), start=1):
            time.sleep(delay)
            pump(0.05)
            save_png(args.session_dir, f"boot-{index:02d}", shot(f"session-boot-{index:02d}.ppm", settle=0.35))

    check("boot reaches 'kernel ready'", wait_for("AURORA OS: kernel ready"))
    text = buf.decode(errors="replace")
    for marker in ["heap ready", "IDT, PIC, PIT ready", "framebuffer 1024x768"]:
        check(f"boot log: {marker}", marker in text)
    geometry = re.search(rb"viewport (\d+)x(\d+)\+(\d+)\+(\d+)", buf)
    check("boot log: viewport geometry", geometry is not None)
    vw, vh, vx, vy = map(int, geometry.groups())
    VIEWPORT = (vx, vy, vx + vw, vy + vh)
    wait_for("aurora> ")
    refresh_viewport()

    out = cmd("calc (2+3)*4")
    check("shell: calc", "20" in out, out)
    out = cmd("ps")
    check("shell: ps shows kernel threads", "kmain" in out and "worker-a" in out and "worker-b" in out, out)
    time.sleep(1.5)
    out1 = cmd("kinfo")
    time.sleep(1.0)
    out2 = cmd("kinfo")
    def field(o, k):
        return int(o.split(k + "=")[1].split()[0])
    check("timer ticks advance (PIT IRQ0)", field(out2, "ticks") > field(out1, "ticks") + 50, (out1, out2))
    check("context switches happen (preemption)", field(out2, "switches") > 20, out2)
    check("worker-a runs preemptively", field(out2, "worker_a") > field(out1, "worker_a"), (out1, out2))
    check("worker-b runs preemptively", field(out2, "worker_b") > field(out1, "worker_b"), (out1, out2))

    out = cmd("mkdir /tmp/qt")
    out = cmd("write /tmp/qt/f.txt booted")
    out = cmd("cat /tmp/qt/f.txt")
    check("vfs works in kernel", "booted" in out, out)
    out = cmd("spawn job 2 30"); out = cmd("free")
    check("frame allocator reports memory", "Frames:" in out, out)

    # The on-screen terminal is a second, independent path into the same shell:
    # PS/2 IRQ -> Rust scancode decoder -> kernel UI state -> Os::exec.
    monitor("sendkey 3"); time.sleep(1.0)
    check("window shortcut focuses the terminal", wait_for("[ui] window=Terminal", timeout=5))
    refresh_viewport()
    terminal_before = shot("terminal.ppm")
    type_text("calc 42")
    monitor("sendkey ret")
    check("graphical terminal runs a typed shell command", wait_for("[ui] user@aurora:/home/user$ calc 42 => 42", timeout=10))
    out = cmd("kinfo")
    check("graphical terminal command counter advances", field(out, "ui_cmds") == 1, out)
    terminal_after = shot("terminal-after.ppm")
    save_png(args.session_dir, "terminal-command", terminal_after)
    check("graphical terminal paints the command result", screen_content(terminal_before) != screen_content(terminal_after))
    type_text("open x")
    monitor("sendkey ret")
    check(
        "terminal translates the open marker instead of hiding it",
        wait_for("[ui] user@aurora:/home/user$ open x => open:x", timeout=10),
    )

    # Overflow the terminal so all three scroll behaviors can be measured: the
    # newest lines follow, Page Up pauses, and Home/End/typing restore follow.
    for _ in range(3):
        type_text("help")
        monitor("sendkey ret")
    check(
        "terminal output overflows the viewport",
        wait_for_count("[ui] user@aurora:/home/user$ help =>", 3, timeout=15),
    )
    time.sleep(1.0)
    overflow_shot = shot("terminal-overflow.ppm")
    save_png(args.evidence_dir, "terminal-follow", overflow_shot)
    save_png(args.session_dir, "terminal-overflow", overflow_shot)
    out = cmd("kinfo")
    follow_scroll = field(out, "scroll")
    check("terminal auto-follows overflown output", field(out, "follow") == 1 and follow_scroll > 0, out)

    monitor("sendkey pgup")
    time.sleep(0.8)
    out = cmd("kinfo")
    paused_scroll = field(out, "scroll")
    check(
        "PageUp pauses terminal auto-follow",
        field(out, "follow") == 0 and paused_scroll < follow_scroll,
        out,
    )
    paused_shot = shot("terminal-paused.ppm")
    save_png(args.evidence_dir, "terminal-paused", paused_shot)
    check(
        "paused terminal shows older output",
        screen_content(overflow_shot) != screen_content(paused_shot),
    )

    monitor("sendkey home")
    time.sleep(0.8)
    out = cmd("kinfo")
    check(
        "Home jumps terminal to oldest output",
        field(out, "scroll") == 0 and field(out, "follow") == 0,
        out,
    )

    monitor("sendkey end")
    time.sleep(0.8)
    out = cmd("kinfo")
    check(
        "End resumes terminal at newest output",
        field(out, "scroll") == follow_scroll and field(out, "follow") == 1,
        out,
    )

    monitor("sendkey pgup")
    time.sleep(0.5)
    type_text("x")
    time.sleep(0.8)
    out = cmd("kinfo")
    check(
        "typing resumes terminal auto-follow",
        field(out, "scroll") == follow_scroll and field(out, "follow") == 1,
        out,
    )
    monitor("sendkey backspace")
    time.sleep(0.5)
    save_png(args.evidence_dir, "terminal-resumed", shot("terminal-resumed.ppm"))

    monitor("sendkey esc")
    check("Esc returns to Overview", wait_for("[ui] window=System Overview", timeout=5))
    refresh_viewport()
    monitor("sendkey f6")
    check("function keys open windows", wait_for("[ui] window=Render Lab", timeout=5))
    refresh_viewport()
    monitor("sendkey f1"); time.sleep(0.8); refresh_viewport()

    a = shot("live.ppm")
    check("framebuffer is not blank", len(set(a[15::3 * 211])) > 3)
    monitor("sendkey 6")
    time.sleep(1.5)
    refresh_viewport()
    b = shot("render-lab.ppm")
    save_png(args.session_dir, "workspace-render-lab", b)
    check("keyboard IRQ switches workspace (document changed)", screen_content(a) != screen_content(b))
    check("keyboard interrupts counted", field(cmd("kinfo"), "keys") > 0)
    pixels = b.split(b"\n", 3)[3]
    sampled_colors = {pixels[i:i + 3] for i in range(0, len(pixels), 3 * 503)}
    check("render lab paints multiple Rust-rendered colors", len(sampled_colors) > 4, len(sampled_colors))
    monitor("sendkey 4"); time.sleep(1.5); refresh_viewport()
    c = shot("files.ppm")
    save_png(args.session_dir, "workspace-files", c)
    check("file workspace differs from render lab", screen_content(c) != screen_content(b))
    monitor("sendkey 5"); time.sleep(1.5); refresh_viewport()
    d = shot("monitor.ppm")
    save_png(args.session_dir, "workspace-monitor", d)
    check("system monitor workspace is rendered", screen_content(d) != screen_content(c))
    check("window opens are counted", field(cmd("kinfo"), "ui_opens") >= 5)

    # Window manager: every opened app stays in the stack with one focused
    # window. The counters come from the kernel, not from this test.
    out = cmd("kinfo")
    check("window manager keeps every opened app", field(out, "windows") >= 5, out)
    check("window manager reports the focused app", field(out, "focusapp") == 5, out)
    save_png(args.session_dir, "desktop-windows", shot("desktop-windows.ppm"))

    monitor("sendkey alt-tab"); time.sleep(0.9); refresh_viewport()
    out_tab = cmd("kinfo")
    check("Alt+Tab cycles the focused window", field(out_tab, "focusapp") != field(out, "focusapp"), (out, out_tab))
    save_png(args.session_dir, "focus-terminal", shot("focus-terminal.ppm"))

    monitor("sendkey ctrl-k"); time.sleep(0.8)
    out = cmd("kinfo")
    check("Ctrl+K opens the app launcher", field(out, "launcher") == 1, out)
    save_png(args.session_dir, "launcher", shot("launcher.ppm"))
    type_text("files"); time.sleep(0.6)
    save_png(args.session_dir, "launcher-filter", shot("launcher-filter.ppm"))
    monitor("sendkey ret"); time.sleep(1.2); refresh_viewport()
    out = cmd("kinfo")
    check("launcher opens the filtered app", field(out, "launcher") == 0 and field(out, "focusapp") == 4, out)

    monitor("sendkey ctrl-t"); time.sleep(0.8)
    out_theme = cmd("kinfo")
    check("Ctrl+T changes the theme accent", field(out_theme, "theme") == 2, out_theme)
    save_png(args.session_dir, "theme-cyan", shot("theme-cyan.ppm"))

    monitor("sendkey ctrl-m"); time.sleep(0.9)
    out = cmd("kinfo")
    check("Ctrl+M minimizes the focused window", field(out, "minimized") >= 1, out)
    monitor("sendkey ctrl-w"); time.sleep(0.9)
    out_close = cmd("kinfo")
    check("Ctrl+W closes a window", field(out_close, "windows") == field(out, "windows") - 1, (out, out_close))

    check("shell: tree renders a real hierarchy", "|--" in cmd("tree /etc"))
    check("shell: stat reports the real file size", "Size: 7 bytes" in cmd("stat /etc/hostname"))
    out = cmd("theme")
    check("shell: theme reports the active palette", "accent=" in out and "wallpaper=" in out, out)
    cmd("open about:home")
    check("shell: bookmark stores a URL", "saved about:home" in cmd("bookmark"))
    check("shell: bookmarks lists the stored URL", "about:home" in cmd("bookmarks"))

    # Real QEMU screenshots of every kernel app page the desktop shares with
    # the browser build. The crop comes from the kernel's logged content rect,
    # and the pixel gates prove each surface is cream paper, not dark chrome.
    if args.app_screenshots:
        pages = [
            ("overview", "f1", None, "[ui] window=System Overview"),
            ("browser", "f2", None, "[ui] window=Horizon Browser"),
            ("editor", None, "editor", "[ui] window=Editor"),
            ("settings", None, "settings", "[ui] window=Settings"),
            ("calculator", None, "calculator", "[ui] window=Calculator"),
        ]
        previous_page = None
        for name, key, query, marker in pages:
            mark = len(buf)
            if key:
                monitor(f"sendkey {key}")
            else:
                monitor("sendkey ctrl-k")
                time.sleep(0.4)
                type_text(query)
                monitor("sendkey ret")
            check(f"kernel app opens: {name}", wait_for_new(mark, marker), marker)
            refresh_viewport()
            time.sleep(1.0)
            full = shot(f"app-{name}.ppm")
            page = crop_ppm(full, VIEWPORT)
            save_png(args.app_screenshots, name, full)
            save_png(args.app_screenshots, name + "-page", page)
            paper, body, luma = page_metrics(page)
            check(
                f"kernel page is cream: {name}",
                paper >= 0.5,
                f"paper={paper:.3f} body={body:.3f}",
                evidence=True,
            )
            check(f"kernel page is bright: {name}", luma > 180, f"luma={luma:.1f}", evidence=True)
            if previous_page is not None:
                check(f"kernel page differs: {name}", page != previous_page)
            previous_page = page

    out = cmd("poweroff", wait="powering off", timeout=5)
    try:
        qemu.wait(timeout=10)
        check("ACPI poweroff terminates QEMU", True)
    except subprocess.TimeoutExpired:
        check("ACPI poweroff terminates QEMU", False)
finally:
    if qemu.poll() is None:
        qemu.kill()
    qemu.wait(timeout=10)
    shutil.rmtree(tmp, ignore_errors=True)
print(f"\n{passed} QEMU boot tests passed ({'ISO' if args.iso else 'ELF'})")
