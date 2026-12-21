#!/usr/bin/env python3
"""Génère les images PNG de démonstration et de test.

Les PNG ne sont pas versionnés (binaires) : ce script les régénère de
façon déterministe, bibliothèque standard uniquement. Dimensions
identiques aux assets d'origine, car les diagnostics de résolution et
de débordement en dépendent :

- banniere.png / grande.png : 1600x800
- haute.png                 : 1600x3200
- petite.png                : 120x60 (basse résolution volontaire)
"""
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

ASSETS = {
    "examples/assets/banniere.png": (1600, 800),
    "corpus/assets/banniere.png": (1600, 800),
    "tests/fixtures/diagnostics/assets/grande.png": (1600, 800),
    "tests/fixtures/diagnostics/assets/haute.png": (1600, 3200),
    "tests/fixtures/diagnostics/assets/petite.png": (120, 60),
}


def chunk(kind: bytes, data: bytes) -> bytes:
    return (
        struct.pack(">I", len(data))
        + kind
        + data
        + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    )


def png(width: int, height: int) -> bytes:
    # Dégradé horizontal calculé une fois, répété par bandes verticales
    # (rapide même en 1600x3200, dimensions exactes préservées).
    base = bytearray()
    for x in range(width):
        base += bytes((30 + (x * 180 // max(width - 1, 1)), 120, 160))
    rows = []
    band = max(height // 16, 1)
    for y in range(height):
        shift = (y // band) * 4
        row = bytearray(base)
        for i in range(1, len(row), 3):
            row[i] = min(255, 70 + shift + (y * 100 // max(height - 1, 1)))
        rows.append(b"\x00" + bytes(row))
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(b"".join(rows), 6))
        + chunk(b"IEND", b"")
    )


def main() -> None:
    for rel, (width, height) in ASSETS.items():
        path = ROOT / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        if not path.exists():
            path.write_bytes(png(width, height))
            print(f"généré : {rel} ({width}x{height})")


if __name__ == "__main__":
    main()
