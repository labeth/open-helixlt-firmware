/* Cortex-M0APP: runs from AHB SRAM. CREG M0APPMEMMAP keeps 0x2000_0000, so the M0's address 0
   is 0x2000_0000 (spec 02 §5). The top 4 KiB (0x2000_F000) is the SDK mailbox. */
MEMORY
{
  FLASH : ORIGIN = 0x20000000, LENGTH = 40K
  RAM   : ORIGIN = 0x2000A000, LENGTH = 20K
}
