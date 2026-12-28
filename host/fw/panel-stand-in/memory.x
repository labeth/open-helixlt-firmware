/* The panel's processor (spec 06 §1): flash at 0, of which the program takes 128 KB at most; local SRAM. */
MEMORY
{
  FLASH : ORIGIN = 0x00000000, LENGTH = 128K
  RAM   : ORIGIN = 0x10000000, LENGTH = 32K - 32
}
