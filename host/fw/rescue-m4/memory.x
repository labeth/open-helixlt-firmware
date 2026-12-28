/* Rescue image, Cortex-M4: on-chip SRAM only (docs/rescue-image.md §4).
     0x1000_0000   80 KiB  code and read-only data, the M0 image among them
     0x1001_4000   48 KiB  data, bss, entry state, stack (from the end down)
     0x1008_0000  0x280 B  hand-over area of the loader: only read
     0x1008_0280           heap, to 0x1009_0000
     0x1009_0800     16 B  marker of the last exit (ohfw_rescue::start)
     0x2000_0000   44 KiB  M0 program, copied there before every start of the M0
     0x2000_B000    2 KiB  shared with the M0 (ohfw_rescue::link)
   SDRAM is used only to load the vendor image. */
MEMORY
{
  FLASH : ORIGIN = 0x10000000, LENGTH = 80K
  RAM   : ORIGIN = 0x10014000, LENGTH = 48K
}
/* The host image header enters here, not at Reset (src/entry.rs). */
EXTERN(rescue_entry);
