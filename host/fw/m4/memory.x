/* Cortex-M4 image layout.
   The resident loader copies each load segment to its address and jumps to the header entry
   (spec 02 §4.2), with the EMC already set up for the SDRAM at 0x2800_0000. Code, vectors and
   read-only data live in SDRAM ("FLASH"); the header entry is a two-instruction trampoline in
   local SRAM bank 1 (spec 02 §4.3: the entry is Thumb code in local SRAM) that jumps to the
   cortex-m-rt reset handler, which sets SP and VTOR from the vector table.
   Data, bss and the stack are in local SRAM bank 1. Bank 2's first 0x280 bytes are left to
   the loader (spec 02 §2). SDRAM map (8 MiB assumed, spec 02 §2):
     0x2800_0000  2 MiB   code + rodata
     0x2820_0000  4 MiB   heap (alloc)
     0x2860_0000  2 x 768 000 B  frame buffers (spec 07 §1.3)
     0x2878_0000  512 KiB M4<->M0 bulk buffers (MSC sectors, editor frames) */
MEMORY
{
  TRAMP : ORIGIN = 0x10000000, LENGTH = 256
  RAM   : ORIGIN = 0x10000100, LENGTH = 128K - 256
  BANK2 : ORIGIN = 0x10080280, LENGTH = 72K - 0x280
  FLASH : ORIGIN = 0x28000000, LENGTH = 2M
  M0    : ORIGIN = 0x20000000, LENGTH = 60K
}

SECTIONS
{
  .tramp ORIGIN(TRAMP) :
  {
    KEEP(*(.tramp));
  } > TRAMP

  .m0_image ORIGIN(M0) :
  {
    KEEP(*(.m0_image));
  } > M0

  .bank2 (NOLOAD) : ALIGN(8)
  {
    /* the count of failed starts: at the same address in every image (start.rs) */
    KEEP(*(.bank2.starts));
    *(.bank2 .bank2.*);
  } > BANK2
} INSERT AFTER .rodata;
