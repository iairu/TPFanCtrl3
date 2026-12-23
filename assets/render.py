#!/usr/bin/env python3
"""Renders the branding: app.ico and the installer artwork. Needs Pillow and Open Sans.

Run after changing the artwork; the results are committed so that builds do not need Python.
"""
import math, os
from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "packaging", "installer", "art")
BLACK, DARK, EDGE, SILVER, DIM, RED = (12, 13, 14), (23, 24, 26), (58, 61, 66), (195, 199, 204), (120, 124, 131), (217, 43, 43)
FONT = "/usr/share/fonts/truetype/open-sans/OpenSans-%s.ttf"


def blade(cx, cy, size, angle):
    """One fan blade as a polygon; same curve as the in-app icon."""
    s, c = math.sin(angle), math.cos(angle)
    segs = [((-1.6, -1.6), (-5.5, -5.0), (-3.5, -10.0), (1.5, -9.6)), ((1.5, -9.6), (5.0, -9.2), (4.5, -5.0), (1.8, -1.4))]
    pts = []
    for p in segs:
        for i in range(33):
            t = i / 32
            w = ((1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t ** 3)
            x, y = (sum(w[k] * p[k][a] for k in range(4)) for a in (0, 1))
            pts.append((cx + (x * c - y * s) * size / 20, cy + (x * s + y * c) * size / 20))
    return pts


def fan(d, cx, cy, size, colour):
    for k in range(3):
        d.polygon(blade(cx, cy, size, k * math.tau / 3), fill=colour)
    q = size * 0.055
    d.ellipse((cx - q, cy - q, cx + q, cy + q), fill=colour)


def icon(px):
    n = 1024
    im = Image.new("RGBA", (n, n))
    d = ImageDraw.Draw(im)
    m = 0 if px <= 20 else 40
    d.rounded_rectangle((m, m, n - m, n - m), 170, fill=BLACK + (255,), outline=EDGE + (255,), width=0 if px <= 24 else 22)
    fan(d, n / 2, n / 2 - 50, 760, SILVER + (255,))
    bar = 84 if px <= 24 else 52
    d.rectangle((n * 0.30, n - 190, n * 0.70, n - 190 + bar), fill=RED + (255,))
    return im.resize((px, px), Image.LANCZOS)


def art(w, h, draw, name):
    k = 4
    im = Image.new("RGB", (w * k, h * k), BLACK)
    draw(ImageDraw.Draw(im), k)
    im.resize((w, h), Image.LANCZOS).save(os.path.join(OUT, name))


def dialog(d, k):  # 493x312, welcome and finish pages
    f = lambda n, s: ImageFont.truetype(FONT % n, s * k)
    d.rectangle((0, 0, 164 * k, 312 * k), fill=DARK)
    d.rectangle((164 * k, 0, 165 * k, 312 * k), fill=EDGE)
    d.rectangle((0, 0, 46 * k, 3 * k), fill=RED)
    fan(d, 82 * k, 120 * k, 104 * k, SILVER)
    d.text((82 * k, 205 * k), "TPFanCtrl3", font=f("Semibold", 17), fill=(228, 230, 232), anchor="mm")
    d.text((82 * k, 226 * k), "Fan control", font=f("Regular", 11), fill=DIM, anchor="mm")


def banner(d, k):  # 493x58, all other pages
    d.rectangle((0, 0, 46 * k, 2 * k), fill=RED)
    d.rectangle((0, 57 * k, 493 * k, 58 * k), fill=EDGE)
    fan(d, 462 * k, 29 * k, 34 * k, SILVER)


def layout(basic):
    def go(d, k):
        box = lambda x, y, w, h, c: d.rectangle((x * k, y * k, (x + w) * k - 1, (y + h) * k - 1), fill=c)
        box(0, 0, 176, 104, BLACK)
        box(0, 0, 176, 9, (33, 35, 38))
        box(0, 0, 18, 1, RED)
        p = (44, 47, 51)
        if basic:
            box(0, 9, 34, 95, (28, 30, 32))
            box(0, 16, 2, 9, RED)
            for i in range(5): box(7, 19 + 12 * i, 20, 3, DIM if i else SILVER)
            for i in range(4): box(41 + 33 * i, 16, 29, 19, p)
            for i in range(6): box(41 + 44 * (i % 3), 42 + 28 * (i // 3), 40, 23, p)
            box(41, 46, 2, 15, RED)
        else:
            box(4, 13, 33, 20, p); box(4, 36, 33, 64, p)
            for i in range(6): box(9, 41 + 10 * i, 22, 2, DIM if i else SILVER)
            box(4, 38, 2, 8, RED)
            for i in range(4): box(40 + 23 * i, 13, 21, 13, p)
            box(40, 29, 90, 45, p); box(40, 77, 44, 23, p); box(87, 77, 43, 23, p)
            line = [(44, 69), (58, 69), (58, 62), (78, 62), (78, 53), (98, 53), (98, 42), (126, 42)]
            d.line([(x * k, y * k) for x, y in line], fill=SILVER, width=k + 2)
            box(84, 32, 1, 39, RED)
            box(133, 13, 39, 34, p); box(133, 50, 39, 50, p)
            for i in range(5): box(137, 18 + 6 * i, 14 + 4 * (i % 3), 2, DIM)
            for i in range(7): box(137, 55 + 6 * i, 22, 2, DIM); box(164, 54 + 6 * i, 5, 3, SILVER)
    return go


os.makedirs(OUT, exist_ok=True)
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
images = [icon(s) for s in sizes]
images[-1].save(os.path.join(HERE, "app.ico"), sizes=[(s, s) for s in sizes], append_images=images[:-1])
art(493, 312, dialog, "dialog.bmp")
art(493, 58, banner, "banner.bmp")
art(176, 104, layout(False), "layout-pro.bmp")
art(176, 104, layout(True), "layout-basic.bmp")

icon(512).save(os.path.join(HERE, "..", "docs", "logo.png"), optimize=True)
icon(256).save(os.path.join(HERE, "icon.png"), optimize=True)  # Linux: window and AppImage
