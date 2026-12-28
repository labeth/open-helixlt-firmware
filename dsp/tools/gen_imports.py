#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""The import table of sound modules as SHARC assembly (engine/module.h mod_imports): one address
per line of imports.txt, in its order. A symbol the engine lacks fails the link.

Usage: gen_imports.py IMPORTS.TXT OUT.s
"""
import sys


# TRLC-LINKS: REQ-FW-200
def names(text):
    """The symbols, without comments and blank lines."""
    lines = (line.split("#")[0].strip() for line in text.splitlines())
    return [line for line in lines if line]


# TRLC-LINKS: REQ-FW-200
def assembly(symbols):
    """The table and its length."""
    words = "\n".join(f"    .word {s};" for s in symbols)
    return f"""    .section .rodata;
    .global _mod_imports;
_mod_imports:
{words}
    .global _mod_import_count;
_mod_import_count:
    .word {len(symbols)};
"""


# TRLC-LINKS: REQ-FW-200
def main(source, out):
    """Reads the list and writes the table."""
    with open(source, encoding="utf-8") as f:
        text = assembly(names(f.read()))
    with open(out, "w", encoding="utf-8") as f:
        f.write(text)


if __name__ == "__main__":
    main(*sys.argv[1:])
