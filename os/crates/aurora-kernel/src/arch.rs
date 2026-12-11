//! x86-64 hardware access: port I/O, UART, PIC, PIT, IDT, PCI and the Bochs VBE display.

use core::arch::asm;
use core::fmt;

// ------------------------------------------------------------------ ports

#[inline]
pub fn outb(port: u16, v: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack, preserves_flags))
    }
}

#[inline]
pub fn inb(port: u16) -> u8 {
    let v: u8;
    unsafe {
        asm!("in al, dx", out("al") v, in("dx") port, options(nomem, nostack, preserves_flags))
    }
    v
}

#[inline]
pub fn outw(port: u16, v: u16) {
    unsafe {
        asm!("out dx, ax", in("dx") port, in("ax") v, options(nomem, nostack, preserves_flags))
    }
}

#[inline]
pub fn inw(port: u16) -> u16 {
    let v: u16;
    unsafe {
        asm!("in ax, dx", out("ax") v, in("dx") port, options(nomem, nostack, preserves_flags))
    }
    v
}

#[inline]
pub fn outl(port: u16, v: u32) {
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") v, options(nomem, nostack, preserves_flags))
    }
}

#[inline]
pub fn inl(port: u16) -> u32 {
    let v: u32;
    unsafe {
        asm!("in eax, dx", out("eax") v, in("dx") port, options(nomem, nostack, preserves_flags))
    }
    v
}

pub fn interrupts_enabled() -> bool {
    let f: u64;
    unsafe { asm!("pushfq", "pop {}", out(reg) f, options(nomem, preserves_flags)) }
    f & (1 << 9) != 0
}

pub fn cli() {
    unsafe { asm!("cli", options(nomem, nostack)) }
}

pub fn sti() {
    unsafe { asm!("sti", options(nomem, nostack)) }
}

pub fn hlt() {
    unsafe { asm!("hlt", options(nomem, nostack)) }
}

// ----------------------------------------------------------------- serial

const COM1: u16 = 0x3F8;

pub fn serial_init() {
    outb(COM1 + 1, 0x00); // no interrupts
    outb(COM1 + 3, 0x80); // DLAB
    outb(COM1, 0x03); // 38400 baud
    outb(COM1 + 1, 0x00);
    outb(COM1 + 3, 0x03); // 8N1
    outb(COM1 + 2, 0xC7); // FIFO
    outb(COM1 + 4, 0x0B);
}

pub fn serial_write_byte(b: u8) {
    let mut spins = 0u32;
    while inb(COM1 + 5) & 0x20 == 0 {
        spins += 1;
        if spins > 1_000_000 {
            return;
        }
    }
    outb(COM1, b);
}

pub fn serial_read_byte() -> Option<u8> {
    if inb(COM1 + 5) & 1 != 0 {
        Some(inb(COM1))
    } else {
        None
    }
}

pub struct Serial;

impl fmt::Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                serial_write_byte(b'\r');
            }
            serial_write_byte(b);
        }
        Ok(())
    }
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => {{
        use core::fmt::Write;
        let _ = write!($crate::arch::Serial, $($arg)*);
    }};
}

#[macro_export]
macro_rules! kprintln {
    () => { $crate::kprint!("\n") };
    ($($arg:tt)*) => {{ $crate::kprint!($($arg)*); $crate::kprint!("\n"); }};
}

// -------------------------------------------------------------- PIC + PIT

pub fn pic_init() {
    // remap IRQ0-15 to vectors 32-47
    outb(0x20, 0x11);
    outb(0xA0, 0x11);
    outb(0x21, 32);
    outb(0xA1, 40);
    outb(0x21, 4);
    outb(0xA1, 2);
    outb(0x21, 0x01);
    outb(0xA1, 0x01);
    // unmask timer (IRQ0) and keyboard (IRQ1) only
    outb(0x21, 0b1111_1100);
    outb(0xA1, 0xFF);
}

pub fn eoi(irq: u8) {
    if irq >= 8 {
        outb(0xA0, 0x20);
    }
    outb(0x20, 0x20);
}

/// Program the PIT channel 0 for `hz` interrupts per second.
pub fn pit_init(hz: u32) {
    let div = (1_193_182 / hz).clamp(1, 65535) as u16;
    outb(0x43, 0x36);
    outb(0x40, (div & 0xFF) as u8);
    outb(0x40, (div >> 8) as u8);
}

// -------------------------------------------------------------------- IDT

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IdtEntry {
    off_lo: u16,
    sel: u16,
    ist: u8,
    attr: u8,
    off_mid: u16,
    off_hi: u32,
    zero: u32,
}

impl IdtEntry {
    const MISSING: IdtEntry = IdtEntry {
        off_lo: 0,
        sel: 0,
        ist: 0,
        attr: 0,
        off_mid: 0,
        off_hi: 0,
        zero: 0,
    };
    fn new(handler: u64) -> Self {
        IdtEntry {
            off_lo: handler as u16,
            sel: 0x08,
            ist: 0,
            attr: 0x8E, // present, ring 0, interrupt gate (IF cleared on entry)
            off_mid: (handler >> 16) as u16,
            off_hi: (handler >> 32) as u32,
            zero: 0,
        }
    }
}

#[repr(C, packed)]
struct IdtPtr {
    limit: u16,
    base: u64,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::MISSING; 256];

extern "C" {
    static isr_table: [u64; 48];
}

pub fn idt_init() {
    unsafe {
        let idt = &mut *core::ptr::addr_of_mut!(IDT);
        let table = &*core::ptr::addr_of!(isr_table);
        for (i, h) in table.iter().enumerate() {
            idt[i] = IdtEntry::new(*h);
        }
        let ptr = IdtPtr {
            limit: (core::mem::size_of::<[IdtEntry; 256]>() - 1) as u16,
            base: idt.as_ptr() as u64,
        };
        asm!("lidt [{}]", in(reg) &ptr, options(readonly, nostack, preserves_flags));
    }
}

/// Register state saved by `isr_common` (lowest address first).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

// -------------------------------------------------------------------- PCI

pub fn pci_read32(bus: u8, dev: u8, func: u8, off: u8) -> u32 {
    let addr = 0x8000_0000u32
        | ((bus as u32) << 16)
        | ((dev as u32) << 11)
        | ((func as u32) << 8)
        | (off as u32 & 0xFC);
    outl(0xCF8, addr);
    inl(0xCFC)
}

/// Find the first PCI device with the given vendor/device id.
pub fn pci_find(vendor: u16, device: u16) -> Option<(u8, u8, u8)> {
    for bus in 0..=255u8 {
        for dev in 0..32u8 {
            for func in 0..8u8 {
                let id = pci_read32(bus, dev, func, 0);
                if id == 0xFFFF_FFFF {
                    if func == 0 {
                        break;
                    }
                    continue;
                }
                if (id & 0xFFFF) as u16 == vendor && (id >> 16) as u16 == device {
                    return Some((bus, dev, func));
                }
            }
        }
        if bus == 3 {
            break; // QEMU puts everything on bus 0; do not scan the whole space
        }
    }
    None
}

// ---------------------------------------------------------- Bochs VBE LFB

pub struct Display {
    pub lfb: *mut u32,
    pub width: i32,
    pub height: i32,
}

fn vbe_write(index: u16, v: u16) {
    outw(0x1CE, index);
    outw(0x1CF, v);
}

fn vbe_read(index: u16) -> u16 {
    outw(0x1CE, index);
    inw(0x1CF)
}

/// Switch the Bochs/QEMU "std" VGA adapter to a 32 bpp linear framebuffer mode.
pub fn display_init(width: u16, height: u16) -> Option<Display> {
    let (bus, dev, func) = pci_find(0x1234, 0x1111)?;
    let id = vbe_read(0);
    if !(0xB0C0..=0xB0CF).contains(&id) {
        return None;
    }
    let bar0 = pci_read32(bus, dev, func, 0x10) & !0xF;
    vbe_write(4, 0); // disable
    vbe_write(1, width);
    vbe_write(2, height);
    vbe_write(3, 32);
    vbe_write(4, 0x41); // enabled + linear framebuffer
    Some(Display {
        lfb: bar0 as usize as *mut u32,
        width: width as i32,
        height: height as i32,
    })
}

impl Display {
    /// Copy a XRGB framebuffer to the screen starting at row `y0`.
    pub fn blit(&self, pixels: &[u32], w: i32, h: i32, y0: i32) {
        let cols = w.min(self.width) as usize;
        for row in 0..h {
            let dy = y0 + row;
            if dy < 0 || dy >= self.height {
                continue;
            }
            unsafe {
                let src = pixels.as_ptr().add((row * w) as usize);
                let dst = self.lfb.add((dy * self.width) as usize);
                core::ptr::copy_nonoverlapping(src, dst, cols);
            }
        }
    }
}
