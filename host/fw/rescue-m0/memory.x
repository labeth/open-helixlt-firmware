/* Rescue image, Cortex-M0APP: AHB SRAM. The M4 copies the image to 0x2000_0000 before every
   start of this core, so it always starts from clean code and data. The rest of the AHB SRAM
   from 0x2000_B000 on is shared with the M4 (ohfw_rescue::link). */
MEMORY
{
  FLASH : ORIGIN = 0x20000000, LENGTH = 24K
  RAM   : ORIGIN = 0x20006000, LENGTH = 20K
}
