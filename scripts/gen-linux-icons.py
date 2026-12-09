#!/usr/bin/env python3
"""Renders the NexPanel icon (apps/desktop/packaging/linux/icons/hicolor/scalable/apps/nexpanel.svg) as PNG files.

Developer tool, not part of the build: the PNGs are committed. Needs Pillow. The shapes are the
same as in the SVG (a rounded square and the "N" polygon on a 32 unit grid); they are drawn
8x oversampled and scaled down, so the edges are smooth at every size.

  python scripts/gen-linux-icons.py            # hicolor PNGs 16..256 (rounded square)
  python scripts/gen-linux-icons.py --tray     # assets/tray-48.png and tray-64.png (full square)
  python scripts/gen-linux-icons.py --check    # compare tray-32.png with the polygon (sanity check)
"""
import argparse
import pathlib
import sys

from PIL import Image, ImageDraw

REPO = pathlib.Path(__file__).resolve().parent.parent
PACKAGING = REPO / "apps" / "desktop" / "packaging" / "linux"
ASSETS = REPO / "apps" / "desktop" / "assets"

GRID = 32
BACKGROUND = (0x20, 0x27, 0x3C, 255)
FOREGROUND = (0x86, 0xA6, 0xFF, 255)
RADIUS = 6
# Keep in sync with the <path> in nexpanel.svg.
LETTER = [(7, 3), (8, 3), (21, 17), (21, 8), (25, 8), (25, 29), (24.5, 29), (11, 13.5), (11, 24), (7, 24)]
SIZES = (16, 32, 48, 64, 128, 256)
OVERSAMPLE = 8


def render(px: int, rounded: bool) -> Image.Image:
    big = px * OVERSAMPLE
    scale = big / GRID
    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    box = [0, 0, big - 1, big - 1]
    if rounded:
        draw.rounded_rectangle(box, radius=RADIUS * scale, fill=BACKGROUND)
    else:
        draw.rectangle(box, fill=BACKGROUND)
    draw.polygon([(x * scale, y * scale) for x, y in LETTER], fill=FOREGROUND)
    return image.resize((px, px), Image.LANCZOS)


def write_icons() -> None:
    for px in SIZES:
        target = PACKAGING / "icons" / "hicolor" / f"{px}x{px}" / "apps" / "nexpanel.png"
        target.parent.mkdir(parents=True, exist_ok=True)
        render(px, rounded=True).save(target, optimize=True)
        print(target.relative_to(REPO))


def write_tray_icons() -> None:
    # 16..32 px stay hand-made; 48 and 64 px replace the former upscaled copies of tray-32.png.
    for px in (48, 64):
        target = ASSETS / f"tray-{px}.png"
        render(px, rounded=False).save(target, optimize=True)
        print(target.relative_to(REPO))


def check() -> int:
    reference = Image.open(ASSETS / "tray-32.png").convert("RGBA")
    mine = render(32, rounded=False)
    differing = 0
    for y in range(32):
        for x in range(32):
            a = reference.getpixel((x, y))[0] > 0x60
            b = mine.getpixel((x, y))[0] > 0x60
            differing += a != b
    print(f"pixels of tray-32.png that differ from the polygon: {differing} of 1024")
    return 0 if differing <= 40 else 1


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--tray", action="store_true")
    args = parser.parse_args()
    if args.check:
        sys.exit(check())
    write_tray_icons() if args.tray else write_icons()
