/* Aurora kernel: loaded by a Multiboot loader at 1 MiB. */
ENTRY(_start)

SECTIONS
{
    . = 1M;

    .multiboot : ALIGN(4) { KEEP(*(.multiboot)) }
    .boot : ALIGN(16)     { KEEP(*(.boot)) }

    .text : ALIGN(4K)   { *(.text .text.*) }
    .rodata : ALIGN(4K) { *(.rodata .rodata.*) }
    .data : ALIGN(4K)   { *(.data .data.*) }
    .bss : ALIGN(4K)
    {
        *(COMMON)
        *(.bss .bss.*)
    }

    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
