"""Generates the Aeomanic skin (public/skins/aeomanic.wsz).

A very minimal dark classic Winamp skin: flat near-black surfaces, hairline
tracks, a tiny 3x5 pixel font and a single periwinkle accent. Every sprite is
drawn here from scratch; sheet layouts follow Webamp's sprite map.

    python3 -m pip install pillow fonttools
    python3 scripts/make-aeomanic-skin.py
"""

import io
import os
import sys
import zipfile

from PIL import Image, ImageDraw

OUT = os.path.join(os.path.dirname(__file__), "..", "public", "skins", "aeomanic.wsz")

# --- Palette -------------------------------------------------------------------

BG0 = (14, 15, 18)  # window surface
BG1 = (20, 21, 26)  # displays (LCD, marquee, lists)
LINE = (36, 38, 46)  # hairlines and tracks
EDGE = (42, 44, 54)  # window outline
DIM = (92, 96, 108)  # idle glyphs and labels
FG = (205, 208, 218)  # text and active glyphs
ACC = (143, 163, 255)  # the one accent
ACC_DIM = (70, 80, 126)
PRESS = (26, 28, 36)  # pressed button surface
SEL = (32, 35, 54)  # selected playlist row / hovered menu item


def mix(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


# --- 3x5 pixel font ------------------------------------------------------------

GLYPHS = {
    "A": [".#.", "#.#", "###", "#.#", "#.#"],
    "B": ["##.", "#.#", "##.", "#.#", "##."],
    "C": [".##", "#..", "#..", "#..", ".##"],
    "D": ["##.", "#.#", "#.#", "#.#", "##."],
    "E": ["###", "#..", "##.", "#..", "###"],
    "F": ["###", "#..", "##.", "#..", "#.."],
    "G": [".##", "#..", "#.#", "#.#", ".##"],
    "H": ["#.#", "#.#", "###", "#.#", "#.#"],
    "I": ["###", ".#.", ".#.", ".#.", "###"],
    "J": ["..#", "..#", "..#", "#.#", ".#."],
    "K": ["#.#", "#.#", "##.", "#.#", "#.#"],
    "L": ["#..", "#..", "#..", "#..", "###"],
    "M": ["#.#", "###", "###", "#.#", "#.#"],
    "N": ["##.", "#.#", "#.#", "#.#", "#.#"],
    "O": [".#.", "#.#", "#.#", "#.#", ".#."],
    "P": ["##.", "#.#", "##.", "#..", "#.."],
    "Q": [".#.", "#.#", "#.#", "##.", ".##"],
    "R": ["##.", "#.#", "##.", "#.#", "#.#"],
    "S": [".##", "#..", ".#.", "..#", "##."],
    "T": ["###", ".#.", ".#.", ".#.", ".#."],
    "U": ["#.#", "#.#", "#.#", "#.#", "###"],
    "V": ["#.#", "#.#", "#.#", "#.#", ".#."],
    "W": ["#.#", "#.#", "###", "###", "#.#"],
    "X": ["#.#", "#.#", ".#.", "#.#", "#.#"],
    "Y": ["#.#", "#.#", ".#.", ".#.", ".#."],
    "Z": ["###", "..#", ".#.", "#..", "###"],
    "0": ["###", "#.#", "#.#", "#.#", "###"],
    "1": [".#.", "##.", ".#.", ".#.", "###"],
    "2": ["##.", "..#", ".#.", "#..", "###"],
    "3": ["##.", "..#", ".#.", "..#", "##."],
    "4": ["#.#", "#.#", "###", "..#", "..#"],
    "5": ["###", "#..", "##.", "..#", "##."],
    "6": [".##", "#..", "###", "#.#", "###"],
    "7": ["###", "..#", ".#.", ".#.", ".#."],
    "8": ["###", "#.#", "###", "#.#", "###"],
    "9": ["###", "#.#", "###", "..#", "##."],
    '"': ["#.#", "#.#", "...", "...", "..."],
    "@": ["###", "#.#", "#.#", "#..", "###"],
    "…": ["...", "...", "...", "...", "#.#"],
    ".": ["...", "...", "...", "...", ".#."],
    ":": ["...", ".#.", "...", ".#.", "..."],
    "(": ["..#", ".#.", ".#.", ".#.", "..#"],
    ")": ["#..", ".#.", ".#.", ".#.", "#.."],
    "-": ["...", "...", "###", "...", "..."],
    "'": [".#.", ".#.", "...", "...", "..."],
    "!": [".#.", ".#.", ".#.", "...", ".#."],
    "_": ["...", "...", "...", "...", "###"],
    "+": ["...", ".#.", "###", ".#.", "..."],
    "\\": ["#..", "#..", ".#.", "..#", "..#"],
    "/": ["..#", "..#", ".#.", "#..", "#.."],
    "[": ["##.", "#..", "#..", "#..", "##."],
    "]": [".##", "..#", "..#", "..#", ".##"],
    "^": [".#.", "#.#", "...", "...", "..."],
    "&": [".#.", "#.#", ".#.", "#.#", ".##"],
    "%": ["#.#", "..#", ".#.", "#..", "#.#"],
    ",": ["...", "...", "...", ".#.", "#.."],
    "=": ["...", "###", "...", "###", "..."],
    "$": [".##", "##.", ".#.", ".##", "##."],
    "#": ["#.#", "###", "#.#", "###", "#.#"],
    "?": ["##.", "..#", ".#.", "...", ".#."],
    "*": ["...", "#.#", ".#.", "#.#", "..."],
    " ": ["...", "...", "...", "...", "..."],
}
GLYPHS["Å"] = GLYPHS["A"]
GLYPHS["Ä"] = GLYPHS["A"]
GLYPHS["Ö"] = GLYPHS["O"]


def glyph(d, x, y, ch, color):
    for row, bits in enumerate(GLYPHS.get(ch.upper(), GLYPHS["?"])):
        for col, bit in enumerate(bits):
            if bit == "#":
                d.point((x + col, y + row), fill=color)


def text(d, x, y, s, color, spacing=1):
    for ch in s:
        glyph(d, x, y, ch, color)
        x += 3 + spacing


def text_width(s, spacing=1):
    return len(s) * (3 + spacing) - spacing


def text_center(d, box, s, color, spacing=1):
    x0, y0, x1, y1 = box  # inclusive-exclusive
    x = x0 + (x1 - x0 - text_width(s, spacing)) // 2
    y = y0 + (y1 - y0 - 5) // 2
    text(d, x, y, s, color, spacing)


# --- Drawing helpers -----------------------------------------------------------


def sheet(w, h, color=BG0):
    img = Image.new("RGB", (w, h), color)
    return img, ImageDraw.Draw(img)


def rect(d, x, y, w, h, color):
    d.rectangle((x, y, x + w - 1, y + h - 1), fill=color)


def outline(d, x, y, w, h, color):
    d.rectangle((x, y, x + w - 1, y + h - 1), outline=color)


def hline(d, x, y, w, color):
    d.line((x, y, x + w - 1, y), fill=color)


def vline(d, x, y, h, color):
    d.line((x, y, x, y + h - 1), fill=color)


def tri_right(d, x, y, h, color):
    """Right-pointing triangle, `h` rows tall (odd), apex at x + h // 2."""
    for i in range(h // 2 + 1):
        vline(d, x + i, y + i, h - 2 * i, color)


def tri_left(d, x, y, h, color):
    for i in range(h // 2 + 1):
        vline(d, x + h // 2 - i, y + i, h - 2 * i, color)


def tri_up(d, x, y, w, color):
    for i in range(w // 2 + 1):
        hline(d, x + i, y + w // 2 - i, w - 2 * i, color)


# Small 9x9 title-bar glyphs.
def g_close(d, x, y, c):
    for i in range(5):
        d.point((x + 2 + i, y + 2 + i), fill=c)
        d.point((x + 6 - i, y + 2 + i), fill=c)


def g_minimize(d, x, y, c):
    hline(d, x + 2, y + 6, 5, c)


def g_shade(d, x, y, c):
    hline(d, x + 2, y + 2, 5, c)
    hline(d, x + 2, y + 3, 5, c)


def g_unshade(d, x, y, c):
    outline(d, x + 2, y + 2, 5, 5, c)


def g_options(d, x, y, c):
    for yy in (2, 4, 6):
        hline(d, x + 2, y + yy, 5, c)


# Mini transport icons (shade mode, playlist footer), ~5px tall.
def mini_transport(d, x, y, c, xs=(0, 8, 17, 27, 36, 45)):
    px, pl, pa, st, nx, ej = (x + v for v in xs)
    vline(d, px + 1, y, 5, c)
    tri_left(d, px + 2, y, 5, c)
    tri_right(d, pl + 2, y, 5, c)
    vline(d, pa + 2, y, 5, c)
    vline(d, pa + 3, y, 5, c)
    vline(d, pa + 5, y, 5, c)
    vline(d, pa + 6, y, 5, c)
    rect(d, st + 2, y, 5, 5, c)
    tri_right(d, nx + 1, y, 5, c)
    vline(d, nx + 4, y, 5, c)
    tri_up(d, ej + 1, y - 1, 5, c)
    hline(d, ej + 1, y + 4, 5, c)


def lcd_digit(d, x, y, n, color):
    """Thin seven-segment digit in a 9x13 cell."""
    segs = {
        0: "abcdef", 1: "bc", 2: "abged", 3: "abgcd", 4: "fgbc",
        5: "afgcd", 6: "afgedc", 7: "abc", 8: "abcdefg", 9: "abcdfg",
    }[n]
    if "a" in segs: hline(d, x + 2, y + 0, 5, color)
    if "b" in segs: vline(d, x + 7, y + 1, 5, color)
    if "c" in segs: vline(d, x + 7, y + 7, 5, color)
    if "d" in segs: hline(d, x + 2, y + 12, 5, color)
    if "e" in segs: vline(d, x + 1, y + 7, 5, color)
    if "f" in segs: vline(d, x + 1, y + 1, 5, color)
    if "g" in segs: hline(d, x + 2, y + 6, 5, color)


# --- Sheets --------------------------------------------------------------------

files = {}


def save(name, img):
    buf = io.BytesIO()
    img.save(buf, "BMP")
    files[name] = buf.getvalue()


def main_bmp():
    img, d = sheet(275, 116)
    outline(d, 0, 0, 275, 116, EDGE)
    rect(d, 9, 20, 96, 47, BG1)  # status display (clutter bar, time, visualizer)
    hline(d, 108, 37, 159, LINE)  # under the marquee
    text(d, 130, 43, "KBPS", LINE)
    text(d, 170, 43, "KHZ", LINE)
    # about: a single accent pixel diamond
    cx, cy = 259, 98
    for dx, dy in ((0, -1), (-1, 0), (0, 0), (1, 0), (0, 1)):
        d.point((cx + dx, cy + dy), fill=ACC_DIM)
    save("main.bmp", img)


def titlebar_bmp():
    img, d = sheet(344, 87)

    def bar(y, title, focused):
        rect(d, 27, y, 275, 14, BG0)
        outline(d, 27, y, 275, 15, EDGE)
        text_center(d, (27, y, 302, y + 14), title, FG if focused else DIM, spacing=2)
        g_options(d, 27 + 6, y + 3, DIM)
        g_minimize(d, 27 + 244, y + 3, DIM)
        g_shade(d, 27 + 254, y + 3, DIM)
        g_close(d, 27 + 264, y + 3, DIM)

    bar(0, "WINAMP", True)
    bar(15, "WINAMP", False)
    bar(57, "WINAMP", True)
    bar(72, "WINAMP", False)

    # 9x9 buttons: idle / pressed
    for x, y, fn, col in (
        (0, 0, g_options, DIM), (0, 9, g_options, ACC),
        (9, 0, g_minimize, DIM), (9, 9, g_minimize, ACC),
        (0, 18, g_shade, DIM), (9, 18, g_shade, ACC),
        (18, 0, g_close, DIM), (18, 9, g_close, ACC),
        (0, 27, g_unshade, DIM), (9, 27, g_unshade, ACC),
    ):
        rect(d, x, y, 9, 9, BG0)
        fn(d, x, y, col)

    # Shade mode (main window collapsed to its title bar)
    for y, focused in ((29, True), (42, False)):
        rect(d, 27, y, 275, 14, BG0)
        outline(d, 27, y, 275, 14, EDGE)
        g_options(d, 27 + 6, y + 3, DIM)
        g_minimize(d, 27 + 244, y + 3, DIM)
        g_unshade(d, 27 + 254, y + 3, DIM)
        g_close(d, 27 + 264, y + 3, DIM)
        rect(d, 27 + 78, y + 4, 40, 7, BG1)  # visualizer
        mini_transport(d, 27 + 169, y + 5, FG if focused else DIM, xs=(0, 7, 17, 26, 35, 46))

    # Shade position bar + thumbs
    rect(d, 0, 36, 17, 7, BG0)
    hline(d, 0, 39, 17, LINE)
    for x in (17, 20, 23):
        rect(d, x, 36, 3, 7, BG0)
        vline(d, x + 1, 37, 5, ACC)

    # Clutter bar
    for x, idle in ((304, DIM), (312, LINE)):
        rect(d, x, 0, 8, 43, BG1)
        for letter, top in (("O", 4), ("A", 12), ("I", 19), ("D", 26), ("V", 34)):
            glyph(d, x + 3, top, letter, idle)
    for letter, x, y, h in (("O", 304, 47, 8), ("A", 312, 55, 7), ("I", 320, 62, 7), ("D", 328, 69, 8), ("V", 336, 77, 7)):
        rect(d, x, y, 8, h, BG1)
        glyph(d, x + 3, y + 1, letter, ACC)
    save("titlebar.bmp", img)


def cbuttons_bmp():
    img, d = sheet(136, 36)

    def button(x, y, w, h, pressed, draw):
        rect(d, x, y, w, h, PRESS if pressed else BG0)
        outline(d, x, y, w, h, ACC_DIM if pressed else LINE)
        draw(x, y, ACC if pressed else FG)

    # Every icon is exactly 7px tall (rows 5-11) and centred on the button's
    # middle column; bars run the full height of the triangles beside them.
    icons = [
        (0, 23, lambda x, y, c: (vline(d, x + 9, y + 5, 7, c), tri_left(d, x + 10, y + 5, 7, c))),
        (23, 23, lambda x, y, c: tri_right(d, x + 10, y + 5, 7, c)),
        (46, 23, lambda x, y, c: (rect(d, x + 8, y + 5, 2, 7, c), rect(d, x + 13, y + 5, 2, 7, c))),
        (69, 23, lambda x, y, c: rect(d, x + 8, y + 5, 7, 7, c)),
        (92, 22, lambda x, y, c: (tri_right(d, x + 8, y + 5, 7, c), vline(d, x + 12, y + 5, 7, c))),
    ]
    for x, w, draw in icons:
        for y, pressed in ((0, False), (18, True)):
            button(x, y, w, 18, pressed, draw)
    for y, pressed in ((0, False), (16, True)):
        button(114, y, 22, 16, pressed, lambda x, yy, c: (tri_up(d, x + 7, yy + 5, 7, c), hline(d, x + 7, yy + 10, 7, c)))
    save("cbuttons.bmp", img)


def toggle(d, x, y, w, h, label, on, pressed):
    rect(d, x, y, w, h, PRESS if pressed else BG0)
    outline(d, x, y, w, h, ACC_DIM if on else LINE)
    text_center(d, (x, y, x + w, y + h), label, ACC if on else DIM)


def shufrep_bmp():
    img, d = sheet(92, 85)
    for i, (on, pressed) in enumerate(((False, False), (False, True), (True, False), (True, True))):
        toggle(d, 0, i * 15, 28, 15, "REP", on, pressed)
        toggle(d, 28, i * 15, 47, 15, "SHUFFLE", on, pressed)
    for x, label in ((0, "EQ"), (23, "PL")):
        toggle(d, x, 61, 23, 12, label, False, False)
        toggle(d, x, 73, 23, 12, label, True, False)
        toggle(d, x + 46, 61, 23, 12, label, False, True)
        toggle(d, x + 46, 73, 23, 12, label, True, True)
    save("shufrep.bmp", img)


def posbar_bmp():
    img, d = sheet(307, 10)
    hline(d, 0, 4, 248, LINE)
    hline(d, 0, 5, 248, LINE)
    for x, c in ((248, FG), (278, ACC)):
        rect(d, x, 0, 29, 10, BG0)
        rect(d, x + 4, 3, 21, 4, c)
    save("posbar.bmp", img)


def volume_bmp():
    img, d = sheet(68, 433)
    for k in range(28):
        y = k * 15
        hline(d, 0, y + 6, 68, LINE)
        fill = round(k / 27 * 61)
        if fill:
            hline(d, 0, y + 6, fill, mix(ACC_DIM, ACC, k / 27))
    for x, c in ((15, FG), (0, ACC)):
        rect(d, x, 422, 14, 11, BG0)
        rect(d, x + 5, 423, 4, 9, c)
    save("volume.bmp", img)


def balance_bmp():
    img, d = sheet(47, 433)
    for k in range(28):
        y = k * 15
        hline(d, 9, y + 6, 38, mix(LINE, ACC_DIM, k / 27))
        d.point((9 + 19, y + 5), fill=DIM)  # centre tick
    for x, c in ((15, FG), (0, ACC)):
        rect(d, x, 422, 14, 11, BG0)
        rect(d, x + 5, 423, 4, 9, c)
    save("balance.bmp", img)


def monoster_bmp():
    img, d = sheet(56, 24)
    for y, on in ((0, True), (12, False)):
        rect(d, 0, y, 29, 12, BG0)
        text_center(d, (0, y, 29, y + 12), "STEREO", ACC if on else LINE)
        rect(d, 29, y, 27, 12, BG0)
        text_center(d, (29, y, 56, y + 12), "MONO", ACC if on else LINE)
    save("monoster.bmp", img)


def playpaus_bmp():
    img, d = sheet(48, 9, BG1)
    tri_right(d, 3, 1, 7, ACC)
    rect(d, 9 + 3, 1, 2, 7, FG)
    rect(d, 9 + 6, 1, 2, 7, FG)
    rect(d, 18 + 3, 2, 5, 5, DIM)
    d.point((37, 4), fill=ACC_DIM)  # not working
    d.point((40, 4), fill=ACC)  # working
    save("playpaus.bmp", img)


def numbers_bmp():
    # Digits 0-9 at x = 9n. numbers.bmp borrows its minus sign from the middle
    # row of the "2"; nums_ex.bmp adds a blank cell and a minus cell after the 9.
    for name, w in (("numbers.bmp", 90), ("nums_ex.bmp", 108)):
        img, d = sheet(w, 13, BG1)
        for n in range(10):
            lcd_digit(d, n * 9, 0, n, FG)
        if w == 108:
            hline(d, 99 + 2, 6, 5, FG)
        save(name, img)


FONT_ROWS = [
    "abcdefghijklmnopqrstuvwxyz\"@  ",
    "0123456789….:()-'!_+\\/[]^&%,=$#",
    "ÅÖÄ?*",
]


def text_bmp():
    img, d = sheet(155, 18, BG0)  # text sits straight on the window surface
    for r, row in enumerate(FONT_ROWS):
        for c, ch in enumerate(row):
            glyph(d, c * 5, r * 6, ch, FG)
    save("text.bmp", img)


def eqmain_bmp():
    img, d = sheet(275, 315)
    # Window background
    outline(d, 0, 0, 275, 116, EDGE)
    for x, label in [(21, "PRE")] + list(zip(range(78, 241, 18), ["60", "170", "310", "600", "1K", "3K", "6K", "12K", "14K", "16K"])):
        text_center(d, (x - 4, 104, x + 18, 109), label, DIM)
    text(d, 62, 38, "+12", LINE)
    text(d, 62, 67, "0", LINE)
    text(d, 62, 94, "-12", LINE)
    # Title bars (focused at 134, idle at 149)
    for y, focused in ((134, True), (149, False)):
        rect(d, 0, y, 275, 14, BG0)
        outline(d, 0, y, 275, 15, EDGE)
        text_center(d, (0, y, 275, y + 14), "EQUALIZER", FG if focused else DIM, spacing=2)
        g_shade(d, 254, y + 3, DIM)
        g_close(d, 264, y + 3, DIM)
    # Close button idle/pressed
    rect(d, 0, 116, 9, 18, BG0)
    g_close(d, 0, 116, DIM)
    g_close(d, 0, 125, ACC)
    # ON / AUTO: idle, on, pressed, on+pressed
    for x, label, w in ((10, "ON", 26), (36, "AUTO", 32)):
        toggle(d, x, 119, w, 12, label, False, False)
        toggle(d, x + 59, 119, w, 12, label, True, False)
        toggle(d, x + 118, 119, w, 12, label, False, True)
        toggle(d, x + 177, 119, w, 12, label, True, True)
    # Band slider backgrounds: 28 frames of 14x63, value grows with the frame
    for n in range(28):
        x, y = 13 + (n % 14) * 15, 164 + (n // 14) * 65
        rect(d, x, y, 14, 63, BG0)
        vline(d, x + 6, y + 2, 59, LINE)
        thumb = round((1 - n / 27) * 51) + 5  # centre of the 11px handle
        mid = 31
        lo, hi = sorted((thumb, mid))
        if hi > lo:
            vline(d, x + 6, y + lo, hi - lo + 1, mix(ACC_DIM, ACC, abs(n - 13.5) / 13.5))
    # Slider thumbs
    for y, c in ((164, FG), (176, ACC)):
        rect(d, 0, y, 11, 11, BG0)
        rect(d, 1, y + 4, 9, 3, c)
    # Presets
    toggle(d, 224, 164, 44, 12, "PRESETS", False, False)
    toggle(d, 224, 176, 44, 12, "PRESETS", True, True)
    # Graph
    rect(d, 0, 294, 113, 19, BG1)
    for y in range(19):
        d.point((115, 294 + y), fill=mix(ACC, ACC_DIM, y / 18))
    hline(d, 0, 314, 113, LINE)
    save("eqmain.bmp", img)


def eq_ex_bmp():
    img, d = sheet(275, 56)
    for y, focused in ((0, True), (15, False)):
        rect(d, 0, y, 275, 14, BG0)
        outline(d, 0, y, 275, 14, EDGE)
        text(d, 6, y + 5, "EQ", FG if focused else DIM)
        hline(d, 61, y + 7, 97, LINE)
        hline(d, 164, y + 7, 43, LINE)
        g_unshade(d, 254, y + 3, DIM)
        g_close(d, 264, y + 3, DIM)
    for x in (1, 4, 7, 11, 14, 17):
        rect(d, x, 30, 3, 7, BG0)
        vline(d, x + 1, 30, 7, ACC)
    rect(d, 1, 38, 9, 18, BG0)
    g_unshade(d, 1, 38, ACC)
    g_minimize(d, 1, 47, ACC)
    rect(d, 11, 38, 9, 18, BG0)
    g_close(d, 11, 38, DIM)
    g_close(d, 11, 47, ACC)
    save("eq_ex.bmp", img)


def pledit_bmp():
    img, d = sheet(280, 186)
    # Top: left corner, title, tile, right corner (focused y=0, idle y=21)
    for y, focused in ((0, True), (21, False)):
        for x, w in ((0, 25), (26, 100), (127, 25), (153, 25)):
            rect(d, x, y, w, 20, BG0)
            hline(d, x, y, w, EDGE)
        vline(d, 0, y, 20, EDGE)
        vline(d, 177, y, 20, EDGE)
        text_center(d, (26, y, 126, y + 14), "PLAYLIST", FG if focused else DIM, spacing=2)
        g_shade(d, 153 + 25 - 12 - 9, y + 3, DIM)
        g_close(d, 153 + 25 - 2 - 9, y + 3, DIM)
    # Sides
    rect(d, 0, 42, 12, 29, BG0)
    vline(d, 0, 42, 29, EDGE)
    rect(d, 31, 42, 20, 29, BG0)
    vline(d, 31 + 19, 42, 29, EDGE)
    vline(d, 31 + 9, 42, 29, LINE)  # scroll groove
    vline(d, 31 + 10, 42, 29, LINE)
    # Scroll handles
    for x, c in ((52, DIM), (61, ACC)):
        rect(d, x, 53, 8, 18, BG0)
        rect(d, x + 3, 54, 2, 16, c)
    # Title-bar button pressed states
    rect(d, 52, 42, 9, 9, BG0)
    g_close(d, 52, 42, ACC)
    rect(d, 62, 42, 9, 9, BG0)
    g_shade(d, 62, 42, ACC)
    rect(d, 150, 42, 9, 9, BG0)
    g_unshade(d, 150, 42, ACC)
    # Shade mode
    rect(d, 72, 57, 25, 14, BG0)
    hline(d, 72, 57, 25, EDGE)
    hline(d, 72, 70, 25, EDGE)
    rect(d, 72, 42, 25, 14, BG0)
    outline(d, 72, 42, 26, 14, EDGE)
    for y in (42, 57):
        rect(d, 99, y, 50, 14, BG0)
        hline(d, 99, y, 50, EDGE)
        hline(d, 99, y + 13, 50, EDGE)
        vline(d, 148, y, 14, EDGE)
        g_unshade(d, 99 + 50 - 12 - 9, y + 3, DIM)
        g_close(d, 99 + 50 - 2 - 9, y + 3, DIM)
    # Bottom: left corner (menus), right corner (time, mini transport, list)
    rect(d, 0, 72, 125, 38, BG0)
    hline(d, 0, 72 + 37, 125, EDGE)
    vline(d, 0, 72, 38, EDGE)
    for x, label in ((14, "ADD"), (43, "REM"), (72, "SEL"), (101, "MISC")):
        text_center(d, (x, 72 + 8, x + 22, 72 + 26), label, DIM)
    rect(d, 126, 72, 150, 38, BG0)
    hline(d, 126, 72 + 37, 150, EDGE)
    vline(d, 126 + 149, 72, 38, EDGE)
    mini_transport(d, 126 + 3, 72 + 24, DIM, xs=(0, 7, 15, 24, 33, 41))
    text_center(d, (126 + 106, 72 + 8, 126 + 128, 72 + 26), "LIST", DIM)
    for i in range(3):  # resize grip
        d.point((126 + 146 - 3 * i, 72 + 34), fill=LINE)
        d.point((126 + 146, 72 + 34 - 3 * i), fill=LINE)
    rect(d, 179, 0, 25, 38, BG0)
    hline(d, 179, 37, 25, EDGE)
    rect(d, 205, 0, 75, 38, BG0)
    hline(d, 205, 37, 75, EDGE)
    rect(d, 205 + 2, 12, 72, 18, BG1)
    # Menu items: idle / hovered
    menus = [
        (0, [(111, "URL"), (130, "DIR"), (149, "FILE")]),
        (54, [(111, "ALL"), (130, "CROP"), (149, "SEL"), (168, "MISC")]),
        (104, [(111, "INV"), (130, "NONE"), (149, "ALL")]),
        (154, [(111, "SORT"), (130, "INFO"), (149, "OPTS")]),
        (204, [(111, "NEW"), (130, "SAVE"), (149, "LOAD")]),
    ]
    for x, items in menus:
        for y, label in items:
            rect(d, x, y, 22, 18, BG1)
            text_center(d, (x, y, x + 22, y + 18), label, DIM)
            rect(d, x + 23, y, 22, 18, SEL)
            text_center(d, (x + 23, y, x + 45, y + 18), label, ACC)
    for x, h in ((48, 54), (100, 72), (150, 54), (200, 54), (250, 54)):
        rect(d, x, 111, 3, h, ACC_DIM)
    save("pledit.bmp", img)


def gen_bmp():
    sep = (255, 0, 255)
    img, d = sheet(194, 109, sep)
    for y, focused in ((0, True), (21, False)):
        for x in (0, 26, 52, 78, 104, 130):
            rect(d, x, y, 25, 20, BG0)
            hline(d, x, y, 25, EDGE)
        vline(d, 0, y, 20, EDGE)
        vline(d, 130 + 24, y, 20, EDGE)
        g_close(d, 130 + 14, y + 3, DIM)
    rect(d, 0, 42, 125, 14, BG0)
    hline(d, 0, 55, 125, EDGE)
    vline(d, 0, 42, 14, EDGE)
    rect(d, 0, 57, 125, 14, BG0)
    hline(d, 0, 70, 125, EDGE)
    vline(d, 124, 57, 14, EDGE)
    for i in range(3):
        d.point((120 - 3 * i, 67), fill=LINE)
        d.point((120, 67 - 3 * i), fill=LINE)
    rect(d, 127, 72, 25, 14, BG0)
    hline(d, 127, 85, 25, EDGE)
    for x, w, h, edge_x in ((127, 11, 29, 127), (158, 11, 24, 158), (139, 8, 29, 146), (170, 8, 24, 177)):
        rect(d, x, 42, w, h, BG0)
        vline(d, edge_x, 42, h, EDGE)
    rect(d, 148, 42, 9, 9, BG0)
    g_close(d, 148, 42, ACC)
    # Title letters: 5px cells (3px glyph + margins), 1px separators
    for y, color in ((88, FG), (96, DIM)):
        x = 1
        for letter in "ABCDEFGHIJKLMNOPQRSTUVWXYZ":
            rect(d, x, y, 5, 7, BG0)
            glyph(d, x + 1, y + 1, letter, color)
            x += 6
    save("gen.bmp", img)


def genex_bmp():
    img, d = sheet(98, 1, BG0)
    colors = [
        BG1, FG, BG0, FG, FG, LINE, SEL, BG0, DIM, LINE, BG0, PRESS, BG0,
        BG0, LINE, ACC_DIM, ACC, BG0, ACC, SEL, ACC, SEL,
    ]
    for i, c in enumerate(colors):
        d.point((48 + 2 * i, 0), fill=c)
    save("genex.bmp", img)


def viscolor():
    rows = [BG1, LINE]
    rows += [mix(ACC, ACC_DIM, i / 15) for i in range(16)]  # spectrum, top to bottom
    rows += [mix(ACC, ACC_DIM, i / 4) for i in range(5)]  # oscilloscope
    rows += [FG]  # peaks
    files["viscolor.txt"] = "".join(f"{r},{g},{b}\r\n" for r, g, b in rows).encode()


def pledit_txt():
    h = lambda c: "#%02X%02X%02X" % c
    files["pledit.txt"] = (
        "[Text]\r\n"
        f"Normal={h(DIM)}\r\nCurrent={h(FG)}\r\nNormalBG={h(BG1)}\r\nSelectedBG={h(SEL)}\r\n"
        "Font=AeomanicPixel\r\n"
    ).encode()


for fn in (
    main_bmp, titlebar_bmp, cbuttons_bmp, shufrep_bmp, posbar_bmp, volume_bmp, balance_bmp,
    monoster_bmp, playpaus_bmp, numbers_bmp, text_bmp, eqmain_bmp, eq_ex_bmp, pledit_bmp,
    gen_bmp, genex_bmp, viscolor, pledit_txt,
):
    fn()

files["readme.txt"] = b"Aeomanic - a minimal dark skin. Generated by scripts/make-aeomanic-skin.py.\r\n"

with zipfile.ZipFile(OUT, "w", zipfile.ZIP_DEFLATED) as z:
    for name, data in sorted(files.items()):
        z.writestr(name, data)
print(f"wrote {os.path.normpath(OUT)} ({len(files)} files)")

# The playlist font (Webamp draws playlist rows as text, not skin bitmaps).
sys.path.insert(0, os.path.dirname(__file__))
from aeomanic_font import build  # noqa: E402

FONT = os.path.join(os.path.dirname(__file__), "..", "public", "fonts", "aeomanic-pixel.ttf")
os.makedirs(os.path.dirname(FONT), exist_ok=True)
print(f"wrote {os.path.normpath(FONT)} ({build(FONT)} characters)")
