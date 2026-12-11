//! Boot code in x86-64 assembly (AT&T syntax).
//!
//! 1. A Multiboot 1 header lets GRUB / QEMU `-kernel` load us in 32-bit protected mode.
//! 2. `_start` builds identity-mapped page tables for the first 4 GiB (2 MiB pages),
//!    enables PAE + long mode + paging, loads a 64-bit GDT and far-returns into 64-bit code.
//! 3. `long_mode_entry` sets up segments and the stack and calls Rust's `kmain`.
//! 4. 48 interrupt stubs (CPU exceptions + 16 PIC IRQs) save the full register state
//!    into a `Frame`, call Rust, and *switch stacks* to whatever `Frame` Rust returns.
//!    That single instruction (`mov %rax, %rsp`) is the entire context switch.

use core::arch::global_asm;

global_asm!(
    r#"
    .set MB_MAGIC, 0x1BADB002
    .set MB_FLAGS, 0x00000003            /* page-align modules, provide memory map info */

    .section .multiboot, "a"
    .align 4
    .long MB_MAGIC
    .long MB_FLAGS
    .long -(MB_MAGIC + MB_FLAGS)

    .section .bss
    .align 4096
pml4:       .skip 4096
pdpt:       .skip 4096
pd:         .skip 4096 * 4
    .align 16
    .global MB_MAGIC_SAVED
    .global MB_INFO_SAVED
MB_MAGIC_SAVED: .skip 8
MB_INFO_SAVED:  .skip 8
    .align 16
boot_stack_bottom:
    .skip 1048576
    .global boot_stack_top
boot_stack_top:

    .section .boot, "ax"
    .code32
    .global _start
_start:
    cli
    movl %eax, MB_MAGIC_SAVED
    movl %ebx, MB_INFO_SAVED
    movl $boot_stack_top, %esp

    /* clear page tables (6 pages) */
    movl $pml4, %edi
    xorl %eax, %eax
    movl $(6 * 4096 / 4), %ecx
    rep stosl

    /* PML4[0] -> PDPT */
    movl $pdpt, %eax
    orl  $3, %eax
    movl %eax, pml4

    /* PDPT[0..3] -> four page directories */
    xorl %ecx, %ecx
1:  movl %ecx, %eax
    shll $12, %eax
    addl $pd, %eax
    orl  $3, %eax
    movl %eax, pdpt(,%ecx,8)
    incl %ecx
    cmpl $4, %ecx
    jne  1b

    /* 2048 x 2 MiB pages = 4 GiB identity map; uncached above 3 GiB (MMIO) */
    xorl %ecx, %ecx
2:  movl %ecx, %eax
    shll $21, %eax
    orl  $0x83, %eax                     /* present | writable | huge */
    cmpl $1536, %ecx
    jb   3f
    orl  $0x10, %eax                     /* page-level cache disable */
3:  movl %eax, pd(,%ecx,8)
    incl %ecx
    cmpl $2048, %ecx
    jne  2b

    /* enable PAE */
    movl %cr4, %eax
    orl  $0x20, %eax
    movl %eax, %cr4

    /* load CR3 */
    movl $pml4, %eax
    movl %eax, %cr3

    /* set EFER.LME */
    movl $0xC0000080, %ecx
    rdmsr
    orl  $0x100, %eax
    wrmsr

    /* enable paging (+ protected mode) */
    movl %cr0, %eax
    orl  $0x80000001, %eax
    movl %eax, %cr0

    lgdt gdt_ptr
    pushl $0x08
    pushl $long_mode_entry
    lret

    .align 16
gdt:
    .quad 0
    .quad 0x00AF9A000000FFFF             /* 0x08: 64-bit code */
    .quad 0x00CF92000000FFFF             /* 0x10: data */
gdt_end:
gdt_ptr:
    .word gdt_end - gdt - 1
    .long gdt

    .code64
long_mode_entry:
    movw $0x10, %ax
    movw %ax, %ds
    movw %ax, %es
    movw %ax, %ss
    xorw %ax, %ax
    movw %ax, %fs
    movw %ax, %gs
    movq $boot_stack_top, %rsp
    xorq %rbp, %rbp
    call kmain
4:  cli
    hlt
    jmp 4b

    /* ---------------- interrupt stubs ---------------- */
    .section .text
    .macro ISR_NOERR n
isr\n:
    pushq $0
    pushq $\n
    jmp isr_common
    .endm
    .macro ISR_ERR n
isr\n:
    pushq $\n
    jmp isr_common
    .endm

    ISR_NOERR 0
    ISR_NOERR 1
    ISR_NOERR 2
    ISR_NOERR 3
    ISR_NOERR 4
    ISR_NOERR 5
    ISR_NOERR 6
    ISR_NOERR 7
    ISR_ERR   8
    ISR_NOERR 9
    ISR_ERR   10
    ISR_ERR   11
    ISR_ERR   12
    ISR_ERR   13
    ISR_ERR   14
    ISR_NOERR 15
    ISR_NOERR 16
    ISR_ERR   17
    ISR_NOERR 18
    ISR_NOERR 19
    ISR_NOERR 20
    ISR_ERR   21
    ISR_NOERR 22
    ISR_NOERR 23
    ISR_NOERR 24
    ISR_NOERR 25
    ISR_NOERR 26
    ISR_NOERR 27
    ISR_NOERR 28
    ISR_ERR   29
    ISR_ERR   30
    ISR_NOERR 31
    ISR_NOERR 32
    ISR_NOERR 33
    ISR_NOERR 34
    ISR_NOERR 35
    ISR_NOERR 36
    ISR_NOERR 37
    ISR_NOERR 38
    ISR_NOERR 39
    ISR_NOERR 40
    ISR_NOERR 41
    ISR_NOERR 42
    ISR_NOERR 43
    ISR_NOERR 44
    ISR_NOERR 45
    ISR_NOERR 46
    ISR_NOERR 47

isr_common:
    pushq %rax
    pushq %rcx
    pushq %rdx
    pushq %rbx
    pushq %rbp
    pushq %rsi
    pushq %rdi
    pushq %r8
    pushq %r9
    pushq %r10
    pushq %r11
    pushq %r12
    pushq %r13
    pushq %r14
    pushq %r15
    movq %rsp, %rdi
    cld
    call interrupt_handler
    movq %rax, %rsp                      /* <- the context switch */
    popq %r15
    popq %r14
    popq %r13
    popq %r12
    popq %r11
    popq %r10
    popq %r9
    popq %r8
    popq %rdi
    popq %rsi
    popq %rbp
    popq %rbx
    popq %rdx
    popq %rcx
    popq %rax
    addq $16, %rsp
    iretq

    .section .rodata
    .align 8
    .global isr_table
isr_table:
    .quad isr0,  isr1,  isr2,  isr3,  isr4,  isr5,  isr6,  isr7
    .quad isr8,  isr9,  isr10, isr11, isr12, isr13, isr14, isr15
    .quad isr16, isr17, isr18, isr19, isr20, isr21, isr22, isr23
    .quad isr24, isr25, isr26, isr27, isr28, isr29, isr30, isr31
    .quad isr32, isr33, isr34, isr35, isr36, isr37, isr38, isr39
    .quad isr40, isr41, isr42, isr43, isr44, isr45, isr46, isr47
"#,
    options(att_syntax)
);
