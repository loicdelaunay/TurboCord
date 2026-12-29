#!/usr/bin/env python3
"""Makes icon.png, icon.ico and icon.icns from icon.svg.

Needs rsvg-convert (librsvg2-bin). The results are committed, so that a build
does not depend on it.
"""
import struct
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent


def png(size: int) -> bytes:
    command = ["rsvg-convert", "-w", str(size), "-h", str(size), str(HERE / "icon.svg")]
    return subprocess.run(command, check=True, capture_output=True).stdout


def ico(sizes: list[int]) -> bytes:
    images = [png(size) for size in sizes]
    offset = 6 + 16 * len(images)
    entries = b""
    for size, image in zip(sizes, images):
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset)
        offset += len(image)
    return struct.pack("<HHH", 0, 1, len(images)) + entries + b"".join(images)


def icns(types: dict[bytes, int]) -> bytes:
    chunks = b""
    for kind, size in types.items():
        image = png(size)
        chunks += kind + struct.pack(">I", len(image) + 8) + image
    return b"icns" + struct.pack(">I", len(chunks) + 8) + chunks


(HERE / "icon.png").write_bytes(png(256))
(HERE / "icon.ico").write_bytes(ico([16, 20, 24, 32, 40, 48, 64, 256]))
# The second half are the @2x variants of smaller sizes.
sizes = {b"icp4": 16, b"icp5": 32, b"ic07": 128, b"ic08": 256, b"ic09": 512}
sizes |= {b"ic11": 32, b"ic12": 64, b"ic13": 256, b"ic14": 512, b"ic10": 1024}
(HERE / "icon.icns").write_bytes(icns(sizes))
