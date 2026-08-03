#!/usr/bin/env python3
"""Generates a placeholder Stoat.icns. Replace assets/icon.png with real artwork later."""
import struct, zlib, pathlib, sys

def png(path, size):
    # Flat background with a lighter rounded-ish block: enough to not look like a
    # missing-icon placeholder, no image library required.
    bg, fg = (0x1b, 0x1d, 0x22), (0x6d, 0x9d, 0xf5)
    rows = bytearray()
    inset, radius = size // 5, size // 8
    for y in range(size):
        rows.append(0)  # PNG filter type: none
        for x in range(size):
            inside = inset <= x < size - inset and inset <= y < size - inset
            if inside:
                # knock the corners off the block
                cx = min(x - inset, size - inset - 1 - x)
                cy = min(y - inset, size - inset - 1 - y)
                if cx < radius and cy < radius and (radius - cx) ** 2 + (radius - cy) ** 2 > radius ** 2:
                    inside = False
            rows.extend(fg if inside else bg)
            rows.append(0xFF)
    def chunk(tag, data):
        c = tag + data
        return struct.pack(">I", len(data)) + c + struct.pack(">I", zlib.crc32(c) & 0xFFFFFFFF)
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)  # 8-bit RGBA
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")
    )

out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
for size in (16, 32, 64, 128, 256, 512, 1024):
    png(out / f"icon_{size}x{size}.png", size)
    if size > 16:
        png(out / f"icon_{size // 2}x{size // 2}@2x.png", size)
print(f"wrote iconset to {out}")
