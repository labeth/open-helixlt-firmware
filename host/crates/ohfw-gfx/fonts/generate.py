#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-UI
"""Rasterise the screen fonts and the icon set into the .bin files of this folder.

Text: Open Sans (Apache-2.0, digitized data copyright 2010-2011 Google Corporation), taken from
the directory given as the argument (Debian/Ubuntu package fonts-open-sans). Icons: our own
strokes below. Needs Pillow. Format: see src/font.rs.

    python3 generate.py /usr/share/fonts/truetype/open-sans
"""
import math
import os
import struct
import sys

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
ASCII = [chr(c) for c in range(32, 127)]
LATIN = [chr(c) for c in range(0xA0, 0x100) if c != 0xAD]
EXTRA = [chr(c) for c in (0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2026, 0x2212, 0xD7)]
TEXT = sorted(set(ASCII + LATIN + EXTRA))
KERN = [c for c in ASCII if c.isalnum() or c in ".,-'"]


# TRLC-LINKS: REQ-FW-259
def pack(rows):
    """4-bit coverage, two pixels a byte (high nibble first), rows padded to a byte."""
    out = bytearray()
    for row in rows:
        r = [min(15, (v * 15 + 127) // 255) for v in row]
        if len(r) & 1:
            r.append(0)
        out += bytes(r[i] << 4 | r[i + 1] for i in range(0, len(r), 2))
    return bytes(out)


# TRLC-LINKS: REQ-FW-259
def write(name, metrics, shapes):
    """metrics: (baseline, line height); shapes: glyphs (codepoint, advance in quarter pixels, x, y from
    the line's top, w, h, data); kern: quarter pixels by pair."""
    (ascent, line), (glyphs, kern) = metrics, shapes
    data = bytearray()
    table = bytearray()
    for cp, adv, x, y, w, h, d in sorted(glyphs):
        table += struct.pack("<HHbbBBI", cp, adv, x, y, w, h, len(data))
        data += d
    k = b"".join(struct.pack("<BBbB", ord(a), ord(b), v, 0) for (a, b), v in sorted(kern.items()))
    head = struct.pack("<4sHHBBH", b"OHF1", len(glyphs), len(kern), ascent, line, 0)
    with open(os.path.join(HERE, name + ".bin"), "wb") as f:
        f.write(head + table + k + data)
    print(name, len(head + table + k + data), "bytes")


# TRLC-LINKS: REQ-FW-259
def pixels(im):
    """The packed coverage of a greyscale picture."""
    w, h = im.size
    px = list(im.getdata())
    return pack([px[i * w:(i + 1) * w] for i in range(h)])


# TRLC-LINKS: REQ-FW-259
def glyph(c, font, adv):
    """One character: y counts from the baseline."""
    x0, y0, x1, y1 = font.getbbox(c, anchor="ls")
    x0, y0 = x0 - 1, y0 - 1
    im = Image.new("L", (x1 + 1 - x0, y1 + 1 - y0))
    ImageDraw.Draw(im).text((-x0, -y0), c, 255, font=font, anchor="ls")
    box = im.getbbox()
    if box is None:
        return (ord(c), adv, 0, 0, 0, 0, b"")
    im = im.crop(box)
    return (ord(c), adv, x0 + box[0], y0 + box[1], *im.size, pixels(im))


# TRLC-LINKS: REQ-FW-259
def kerning(big, chars):
    """Pairs that move by at least half a pixel, in quarter pixels; `big` is 16 times the size."""
    one = [c for c in KERN if c in chars]
    pairs = {(a, b): round((big.getlength(a + b) - big.getlength(a) - big.getlength(b)) / 4)
             for a in one for b in one}
    return {k: max(-127, d) for k, d in pairs.items() if abs(d) >= 2}


# TRLC-LINKS: REQ-FW-259
def text(name, face, chars):
    """One font file; face: (path, pixels)."""
    path, px = face
    f = ImageFont.truetype(path, px, layout_engine=ImageFont.Layout.BASIC)
    big = ImageFont.truetype(path, px * 16, layout_engine=ImageFont.Layout.BASIC)
    top = round(px * 0.28) - f.getbbox("H", anchor="ls")[1]
    glyphs = []
    for c in chars:
        cp, adv, x, y, *rest = glyph(c, f, round(big.getlength(c) / 4))
        glyphs.append((cp, adv, x, y + top if rest[0] else 0, *rest))
    write(name, (top, top + round(px * 0.34)), (glyphs, kerning(big, chars)))


# ---- icons: strokes in a 24 x 24 grid ----------------------------------------------------

# TRLC-LINKS: REQ-FW-259
def arc(centre, r, angles):
    """Points of an arc, degrees clockwise from three o'clock (as the screen shows it)."""
    (cx, cy), (a0, a1), n = centre, angles, 28
    return [(cx + r * math.cos(math.radians(a0 + (a1 - a0) * i / n)),
             cy + r * math.sin(math.radians(a0 + (a1 - a0) * i / n))) for i in range(n + 1)]


# TRLC-LINKS: REQ-FW-259
def circle(cx, cy, r):
    return arc((cx, cy), r, (0, 360))


# TRLC-LINKS: REQ-FW-259
def rect(a, b, r=1.5):
    (x0, y0), (x1, y1) = a, b
    return (arc((x0 + r, y0 + r), r, (180, 270)) + arc((x1 - r, y0 + r), r, (270, 360))
            + arc((x1 - r, y1 - r), r, (0, 90)) + arc((x0 + r, y1 - r), r, (90, 180))
            + [(x0, y0 + r)])


# TRLC-LINKS: REQ-FW-259
def wave(y, a, f=math.sin):
    """One and a half periods of height `a` around `y`, across the grid."""
    n = 48
    return [(2.5 + 19 * i / n, y - a * f(3 * math.pi * i / n)) for i in range(n + 1)]


# TRLC-LINKS: REQ-FW-259
def clipped(v):
    return max(-0.62, min(0.62, math.sin(v))) / 0.62


# name: (strokes, filled discs (x, y, r), filled polygons)
ICONS = {
    # sound classes
    "drive": ([wave(12, 6.5, clipped)], [], []),
    "amp": ([rect((2.5, 4), (21.5, 20), 2), [(2.5, 10), (21.5, 10)], [(6, 15), (18, 15)]],
            [(6.5, 7, 1.1), (10.2, 7, 1.1), (13.9, 7, 1.1), (17.6, 7, 1.1)], []),
    "cab": ([rect((3, 2.5), (21, 21.5), 2), circle(12, 12, 6.3)], [(12, 12, 2.2)], []),
    "dynamics": ([[(3, 21), (3, 3)], [(3, 21), (21, 21)], [(3, 19), (11, 10), (21, 6.5)]], [], []),
    "eq": ([[(5, 3), (5, 21)], [(12, 3), (12, 21)], [(19, 3), (19, 21)]],
           [(5, 14.5, 2.8), (12, 7.5, 2.8), (19, 16, 2.8)], []),
    "modulation": ([wave(9, 4), wave(15, 4)], [], []),
    "delay": ([[(4, 4), (4, 20)], [(10, 7.5), (10, 16.5)], [(15.5, 9.8), (15.5, 14.2)]],
              [(20.5, 12, 1.4)], []),
    "reverb": ([arc((4, 12), 6, (-52, 52)), arc((4, 12), 11, (-52, 52)), arc((4, 12), 16, (-48, 48))],
               [(4, 12, 1.8)], []),
    "pitch": ([[(7, 20.5), (7, 4)], [(3, 8), (7, 4), (11, 8)], [(17, 3.5), (17, 20)],
               [(13, 16), (17, 20), (21, 16)]], [], []),
    "synth": ([[(2.5, 18), (8.8, 6), (8.8, 18), (15.1, 6), (15.1, 18), (21.5, 6)]], [], []),
    "keys": ([rect((2.5, 4.5), (21.5, 19.5), 1.5), [(8.8, 14), (8.8, 19.5)], [(15.2, 14), (15.2, 19.5)]],
             [], [[(7, 4.5), (10.6, 4.5), (10.6, 14), (7, 14)],
                  [(13.4, 4.5), (17, 4.5), (17, 14), (13.4, 14)]]),
    "drums": ([[(3, 11), (3, 17.5)], [(21, 11), (21, 17.5)],
               [(12 + 9 * math.cos(t / 14 * math.pi), 17.5 + 3.4 * math.sin(t / 14 * math.pi)) for t in range(15)],
               [(12 + 9 * math.cos(t / 14 * math.pi), 11 + 3.4 * math.sin(t / 14 * math.pi)) for t in range(29)],
               [(12.5, 9.5), (20.5, 2.5)]], [], []),
    "utility": ([circle(12, 12, 8.5), [(12, 12), (17, 7)]], [(12, 12, 1.7)], []),
    "midi": ([circle(12, 12, 9.5)], [(6.3, 12, 1.5), (8, 16, 1.5), (12, 17.7, 1.5), (16, 16, 1.5),
                                      (17.7, 12, 1.5)], []),
    # the unit's own signs
    "guitar": ([circle(8, 16, 5), [(11.5, 12.5), (20, 4)], [(18, 2.5), (21.5, 6)]], [(8, 16, 1.8)], []),
    "mic": ([rect((8.5, 2.5), (15.5, 14), 3.4), arc((12, 11), 7, (0, 180)), [(12, 18), (12, 21.5)]], [], []),
    "tuner": ([arc((12, 18), 10, (180, 360)), [(12, 18), (12, 10.5)]], [(12, 18, 1.8)], []),
    "looper": ([arc((12, 12), 8.5, (-60, 200)), [(12.3, 1), (16.2, 4.6), (12.4, 8.4)]], [], []),
    "tempo": ([[(8, 3), (16, 3), (20, 21), (4, 21), (8, 3)], [(12, 17), (18.5, 6)]], [], []),
    "library": ([rect((3, 3), (10, 10)), rect((14, 3), (21, 10)), rect((3, 14), (10, 21)), rect((14, 14), (21, 21))], [], []),
    "mixer": ([[(5, 3), (5, 21)], [(12, 3), (12, 21)], [(19, 3), (19, 21)], [(2.5, 15), (7.5, 15)],
               [(9.5, 7), (14.5, 7)], [(16.5, 11), (21.5, 11)]], [], []),
    "settings": ([[(3, 7), (21, 7)], [(3, 17), (21, 17)]], [(9, 7, 3), (15.5, 17, 3)], []),
    "snapshot": ([rect((3, 6.5), (21, 20), 2), circle(12, 13, 3.8), [(8.5, 6.5), (10, 3.5), (14, 3.5), (15.5, 6.5)]], [], []),
    "song": ([[(4, 5), (20, 5)], [(4, 12), (20, 12)], [(4, 19), (13, 19)]], [], []),
    "preset": ([rect((3, 4), (21, 20), 2), [(3, 9.5), (21, 9.5)], [(7, 14.8), (14, 14.8)]], [], []),
    "usb": ([[(12, 21), (12, 4)], [(9, 6.5), (12, 2.5), (15, 6.5)], [(12, 17), (6.5, 13.5), (6.5, 10.5)],
             [(12, 14.5), (17.5, 11), (17.5, 8.5)]], [(12, 21, 1.8), (6.5, 9.8, 1.7), (17.5, 8, 1.7)], []),
    "plus": ([[(12, 4), (12, 20)], [(4, 12), (20, 12)]], [], []),
    "check": ([[(4, 13), (9.5, 18.5), (20, 6)]], [], []),
    "cross": ([[(5, 5), (19, 19)], [(19, 5), (5, 19)]], [], []),
    "warning": ([[(12, 3), (22, 20.5), (2, 20.5), (12, 3)], [(12, 9.5), (12, 14.5)]], [(12, 17.6, 1.2)], []),
    "missing": ([circle(12, 12, 9.5), [*arc((12, 9.3), 3, (180, 400)), (12, 12.8), (12, 13.8)]], [(12, 17.2, 1.2)], []),
    "lab": ([[(9, 2.5), (9, 9), (3.5, 19), (5, 21.5), (19, 21.5), (20.5, 19), (15, 9), (15, 2.5)],
             [(7.5, 2.5), (16.5, 2.5)], [(6.5, 15.5), (17.5, 15.5)]], [], []),
    "play": ([], [], [[(6, 3.5), (20.5, 12), (6, 20.5)]]),
    "stop": ([], [], [[(5, 5), (19, 5), (19, 19), (5, 19)]]),
    "record": ([], [(12, 12, 8)], []),
    "left": ([[(15, 4.5), (7.5, 12), (15, 19.5)]], [], []),
    "right": ([[(9, 4.5), (16.5, 12), (9, 19.5)]], [], []),
    "up": ([[(4.5, 15), (12, 7.5), (19.5, 15)]], [], []),
    "down": ([[(4.5, 9), (12, 16.5), (19.5, 9)]], [], []),
    "sharp": ([[(9, 3), (9, 21)], [(15, 3), (15, 21)], [(4.5, 10), (19.5, 8)], [(4.5, 16), (19.5, 14)]], [], []),
    "mute": ([[(15.5, 9), (21.5, 15)], [(21.5, 9), (15.5, 15)]], [], [[(2.5, 9), (6.5, 9), (12, 4.5), (12, 19.5), (6.5, 15), (2.5, 15)]]),
    "bend": ([[(2.5, 18), (9, 18), (13, 15), (16, 5)], [(12.5, 7.5), (16.3, 3.6), (19.6, 7.8)]], [], []),
    "wah": ([[(3, 19), (21, 19)], [(4, 15.5), (20, 8)], [(12, 12), (12, 19)]], [], []),
    "star": ([], [], [[(12 + (9.8 if i % 2 == 0 else 4.2) * math.sin(i * math.pi / 5),
                        12.6 - (9.8 if i % 2 == 0 else 4.2) * math.cos(i * math.pi / 5)) for i in range(10)]]),
}


# TRLC-LINKS: REQ-FW-259
def disc(d, at, r):
    x, y = at
    d.ellipse((x - r, y - r, x + r, y + r), fill=255)


# TRLC-LINKS: REQ-FW-259
def stroke(d, pts, w):
    """A line of width `2 * w` with round joints and ends."""
    d.line(pts, fill=255, width=round(2 * w))
    for p in pts:
        disc(d, p, w)


# TRLC-LINKS: REQ-FW-259
def icon(shape, px, width):
    """One icon, drawn at eight times its size and averaged."""
    lines, discs, polys = shape
    s = 8 * px / 24
    im = Image.new("L", (px * 8, px * 8))
    d = ImageDraw.Draw(im)
    for pts in lines:
        stroke(d, [(x * s, y * s) for x, y in pts], width * 4)
    for x, y, r in discs:
        disc(d, (x * s, y * s), r * s)
    for p in polys:
        d.polygon([(x * s, y * s) for x, y in p], fill=255)
    return pixels(im.resize((px, px), Image.BOX))


# TRLC-LINKS: REQ-FW-259
def icons(px, width):
    glyphs = [(i, px * 4, 0, 0, px, px, icon(shape, px, width)) for i, shape in enumerate(ICONS.values())]
    write(f"icons{px}", (px, px), (glyphs, {}))


# TRLC-LINKS: REQ-FW-259
def main():
    d = sys.argv[1]
    semi, bold = os.path.join(d, "OpenSans-Semibold.ttf"), os.path.join(d, "OpenSans-Bold.ttf")
    text("s", (semi, 16), TEXT)
    text("m", (semi, 20), TEXT)
    text("l", (semi, 28), TEXT)
    text("xl", (bold, 46), [*ASCII, "\u2212", "\u00b0"])
    text("xxl", (bold, 150), list("ABCDEFG-0123456789"))
    icons(20, 2.0)
    icons(28, 2.4)
    icons(48, 3.6)
    with open(os.path.join(HERE, "..", "src", "icon.rs"), "w") as f:
        f.write("// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4\n"
                "//! The icon names, in glyph order. Generated by `fonts/generate.py`; do not edit.\n"
                "\n/// Icon `i` is glyph `i` of the icon fonts.\npub const NAMES: [&str; %d] = [\n" % len(ICONS))
        for n in ICONS:
            f.write(f'    "{n}",\n')
        f.write("];\n")


main()
