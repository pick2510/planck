#!/usr/bin/env python3
# Writes the made-up scene for the preview picture to scene/house.png next to this script. Then, in this folder:
#   cargo run --manifest-path ../../Cargo.toml -p planck-ui-egui --example ui_shot -- social.jsonl
# which writes planck-social.png here.
import zlib, struct, math, random, os
W, H = 320, 240
random.seed(7)
def temp(x, y):
    t = -2.0 + 3.0 * (y / H)                      # sky, colder at the top
    if 40 <= x <= 280 and y >= 70:                 # facade
        t = 6.0 + 1.5 * (y - 70) / 170
        # heat bridge along the floor slab
        t += 2.5 * math.exp(-((y - 150) / 4.0) ** 2)
        # windows: warm glass, warmer frames leaking at the edges
        for wx, wy in ((70, 95), (175, 95), (70, 175), (175, 175)):
            if wx <= x <= wx + 60 and wy <= y <= wy + 45:
                edge = min(x - wx, wx + 60 - x, y - wy, wy + 45 - y)
                t = 11.0 + 7.0 * math.exp(-edge / 3.0)
        # door with a leaking gap at the top
        if 128 <= x <= 160 and 170 <= y <= 240:
            t = 9.0 + 9.0 * math.exp(-(y - 170) / 5.0)
        # roof edge
        if y < 80:
            t += 4.0 * math.exp(-(y - 70) / 3.0)
    # a hot heating pipe crossing low on the left
    d = abs(y - (215 - 0.15 * x))
    if 40 <= x < 125 and y > 150:
        t = max(t, t + 16.0 * math.exp(-(d / 3.0) ** 2) * (1 - x / 250))
    return t + random.gauss(0, 0.12)
rows = b"".join(b"\x00" + b"".join(struct.pack(">H", max(0, min(65535, round((temp(x, y) + 273.15) * 100)))) for x in range(W)) for y in range(H))
def chunk(k, d): return struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d) & 0xffffffff)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 16, 0, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "scene")
os.makedirs(out, exist_ok=True)
open(os.path.join(out, "house.png"), "wb").write(png)
