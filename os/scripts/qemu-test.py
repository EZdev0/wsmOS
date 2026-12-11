#!/usr/bin/env python3
"""Boot the real Aurora kernel in QEMU and verify it end to end.

Checks: boot log, serial shell, scheduler (real context switches), PS/2 keyboard IRQs,
framebuffer output (screendumps differ between pages) and ACPI power off.
"""
import argparse
import os
import select
import shutil
import socket
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KERNEL = os.path.join(ROOT, "dist", "aurora-kernel.elf")
ISO = os.path.join(ROOT, "dist", "aurora.iso")
parser = argparse.ArgumentParser(description="Boot and exercise the wsmOS Aurora kernel in QEMU")
parser.add_argument("--iso", action="store_true", help="boot dist/aurora.iso through GRUB instead of direct Multiboot loading")
args = parser.parse_args()
artifact = ISO if args.iso else KERNEL
if not os.path.isfile(artifact):
    raise SystemExit(f"missing {artifact}; build the kernel or ISO first")
tmp = tempfile.mkdtemp(prefix="wsmo-qemu-")
mon_path = os.path.join(tmp, "mon.sock")
boot_args = ["-cdrom", ISO, "-boot", "d"] if args.iso else ["-kernel", KERNEL]

qemu = subprocess.Popen(
    ["qemu-system-x86_64", *boot_args, "-m", "128", "-display", "none",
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

def monitor(text):
    s = socket.socket(socket.AF_UNIX); s.connect(mon_path)
    time.sleep(0.2); s.send(text.encode() + b"\n"); time.sleep(0.6); s.close()

def shot(name):
    p = os.path.join(tmp, name)
    monitor(f"screendump {p}")
    return open(p, "rb").read()

passed = 0
def check(name, cond, info=""):
    global passed
    if not cond:
        print(f"FAIL - {name} {info}")
        qemu.kill(); sys.exit(1)
    passed += 1; print(f"ok - {name}")

try:
    check("boot reaches 'kernel ready'", wait_for("AURORA OS: kernel ready"))
    text = buf.decode(errors="replace")
    for marker in ["heap ready", "IDT, PIC, PIT ready", "framebuffer 1024x768"]:
        check(f"boot log: {marker}", marker in text)
    wait_for("aurora> ")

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

    a = shot("live.ppm")
    check("framebuffer is not blank", len(set(a[15::3 * 211])) > 3)
    monitor("sendkey 6")
    time.sleep(1.5)
    b = shot("render-lab.ppm")
    check("keyboard IRQ switches workspace (screen changed)", a != b)
    check("keyboard interrupts counted", field(cmd("kinfo"), "keys") > 0)
    pixels = b.split(b"\n", 3)[3]
    sampled_colors = {pixels[i:i + 3] for i in range(0, len(pixels), 3 * 503)}
    check("render lab paints multiple Rust-rendered colors", len(sampled_colors) > 4, len(sampled_colors))
    monitor("sendkey 4"); time.sleep(1.5)
    c = shot("files.ppm")
    check("file workspace differs from render lab", c != b)
    monitor("sendkey 5"); time.sleep(1.5)
    d = shot("monitor.ppm")
    check("system monitor workspace is rendered", d != c)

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
