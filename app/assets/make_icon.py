"""Builds assets/rdrflow.ico: the brand app icon (the delta-wave mark in `on-accent` on an
`accent` tile), drawn from the mark's 64-unit geometry at every size Windows asks for.
Pure standard library. Run:  python -I assets/make_icon.py
"""
import struct
import zlib
from pathlib import Path

ACCENT = (0x22, 0xC3, 0xE6)
INK = (0x0A, 0x0E, 0x13)
# (x, y, height) of the seven bars in the 64-unit box; each is 5 wide with 1.5 corner radius
BARS = [(4, 22, 10), (12, 14, 18), (20, 20, 12), (28, 34, 8), (36, 34, 16), (44, 34, 10), (52, 12, 20)]
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SS = 4  # supersampling per axis


def rounded(px, py, x0, y0, x1, y1, r):
    """Whether (px, py) lies inside a rounded rectangle."""
    if px < x0 or px > x1 or py < y0 or py > y1:
        return False
    cx = min(max(px, x0 + r), x1 - r)
    cy = min(max(py, y0 + r), y1 - r)
    return (px - cx) ** 2 + (py - cy) ** 2 <= r * r


def render(n):
    k = n * 0.70 / 64.0  # the mark takes the middle 70 % of the tile
    off_x = n * 0.15 + 1.5 * k  # the bars span x 4..57 of 64: centre them
    off_y = n * 0.15
    tile_r = n * 0.22
    out = bytearray()
    for y in range(n):
        out.append(0)  # PNG filter: none
        for x in range(n):
            tile = ink = 0
            for sy in range(SS):
                for sx in range(SS):
                    px = x + (sx + 0.5) / SS
                    py = y + (sy + 0.5) / SS
                    if not rounded(px, py, 0, 0, n, n, tile_r):
                        continue
                    tile += 1
                    for bx, by, bh in BARS:
                        if rounded(px, py, off_x + bx * k, off_y + by * k, off_x + (bx + 5) * k, off_y + (by + bh) * k, 1.5 * k):
                            ink += 1
                            break
            total = SS * SS
            if tile == 0:
                out += bytes((0, 0, 0, 0))
                continue
            t = ink / tile
            rgb = [round(ACCENT[c] + (INK[c] - ACCENT[c]) * t) for c in range(3)]
            out += bytes((*rgb, round(255 * tile / total)))
    return bytes(out)


def png(n, raw):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def dib(n, raw):
    """Classic icon image: BITMAPINFOHEADER, BGRA rows bottom-up, then an empty 1-bit mask.
    Used below 256 px, where some Windows surfaces do not read PNG-compressed icons."""
    stride = 1 + n * 4
    rows = [raw[y * stride + 1:(y + 1) * stride] for y in range(n)]
    body = bytearray()
    for row in reversed(rows):
        for x in range(n):
            r, g, b_, a_ = row[x * 4:x * 4 + 4]
            body += bytes((b_, g, r, a_))
    mask_row = bytes(((n + 31) // 32) * 4)
    header = struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, len(body) + len(mask_row) * n, 0, 0, 0, 0)
    return header + bytes(body) + mask_row * n


def main():
    images = []
    for n in SIZES:
        raw = render(n)
        images.append((n, png(n, raw) if n >= 256 else dib(n, raw)))
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = b""
    for n, data in images:
        entries += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    out = Path(__file__).with_name("rdrflow.ico")
    out.write_bytes(header + entries + b"".join(d for _, d in images))
    print(f"{out.name}: {len(images)} sizes, {out.stat().st_size} bytes")


if __name__ == "__main__":
    main()
