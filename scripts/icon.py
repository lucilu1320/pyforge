#!/usr/bin/env python3
"""Builds the PyForge icon and every export of it.

    python3 scripts/icon.py

Writes assets/icon.svg (the master), 1024 px and 256 px PNGs, and a macOS
.icns. Needs `rsvg-convert` (librsvg) and Pillow.

The drawing follows Apple's icon guidance for Liquid Glass: one idea, made of
a few filled, overlapping, semi-transparent shapes, centred on the icon grid.
The idea is Python's `>>>` prompt, coloured like metal coming out of a forge.
"""

import math
import subprocess
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets"

CANVAS = 1024
BODY = 824  # macOS icon grid: the tile sits inside a 100 px margin
CX = CY = CANVAS / 2


def squircle(size: float, n: float = 5.0, steps: int = 360) -> str:
    """A superellipse: corners that ease in, as on Apple's icon shape."""
    a = size / 2
    pts = []
    for i in range(steps):
        t = 2 * math.pi * i / steps
        c, s = math.cos(t), math.sin(t)
        x = CX + a * math.copysign(abs(c) ** (2 / n), c)
        y = CY + a * math.copysign(abs(s) ** (2 / n), s)
        pts.append(f"{x:.2f},{y:.2f}")
    return "M" + " L".join(pts) + " Z"


def chevron(x: float, half_h: float, reach: float) -> str:
    """One `>`: three points, drawn with a round, heavy stroke."""
    return f"M{x:.1f},{CY - half_h:.1f} L{x + reach:.1f},{CY:.1f} L{x:.1f},{CY + half_h:.1f}"


def build_svg(half_h=164.0, reach=142.0, stroke=74.0, step=126.0) -> str:
    body = squircle(BODY)
    # Centre the group on the grid. The round stroke adds the same amount on
    # both sides, so only the three anchor points need centring.
    # A shape that points right looks left-heavy when centred exactly, so the
    # group sits a few pixels right of centre, as a play triangle would.
    width = reach + 2 * step
    x0 = CX - width / 2 + 6
    chevrons = [chevron(x0 + i * step, half_h, reach) for i in range(3)]
    line = f'fill="none" stroke-linecap="round" stroke-linejoin="round" stroke-width="{stroke}"'

    def rim_mask(i: int) -> str:
        # White where the shape is, black where the same shape sits a few
        # pixels down and right: what is left is a thin crescent on the lit
        # edge, the way light catches the lip of a glass layer.
        return (
            f'<mask id="edge{i}" maskUnits="userSpaceOnUse" x="0" y="0" width="{CANVAS}" height="{CANVAS}">'
            f'<path d="{chevrons[i]}" {line} stroke="#fff"/>'
            f'<path d="{chevrons[i]}" {line} stroke="#000" transform="translate(3 5)"/>'
            f"</mask>"
        )

    def layer(i: int, paint: str, opacity: float, edge: float) -> str:
        return (
            f'<path d="{chevrons[i]}" {line} stroke="url(#{paint})" opacity="{opacity}"/>'
            f'<rect width="{CANVAS}" height="{CANVAS}" fill="#fff" opacity="{edge}" mask="url(#edge{i})"/>'
        )

    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {CANVAS} {CANVAS}" width="{CANVAS}" height="{CANVAS}">
  <title>PyForge</title>
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#3A3A44"/>
      <stop offset="0.5" stop-color="#23232B"/>
      <stop offset="1" stop-color="#141418"/>
    </linearGradient>
    <radialGradient id="ember" cx="0.5" cy="0.56" r="0.46">
      <stop offset="0" stop-color="#FF8A2A" stop-opacity="0.22"/>
      <stop offset="0.65" stop-color="#FF6A1A" stop-opacity="0.05"/>
      <stop offset="1" stop-color="#FF6A1A" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="sheen" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.15"/>
      <stop offset="0.40" stop-color="#FFFFFF" stop-opacity="0"/>
    </linearGradient>
    <linearGradient id="rim" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.40"/>
      <stop offset="0.5" stop-color="#FFFFFF" stop-opacity="0.07"/>
      <stop offset="1" stop-color="#FFFFFF" stop-opacity="0.13"/>
    </linearGradient>
    <linearGradient id="hot1" gradientUnits="userSpaceOnUse" x1="0" y1="{CY - half_h - stroke / 2}" x2="0" y2="{CY + half_h + stroke / 2}">
      <stop offset="0" stop-color="#FF6B4A"/>
      <stop offset="1" stop-color="#E0301E"/>
    </linearGradient>
    <linearGradient id="hot2" gradientUnits="userSpaceOnUse" x1="0" y1="{CY - half_h - stroke / 2}" x2="0" y2="{CY + half_h + stroke / 2}">
      <stop offset="0" stop-color="#FFB04A"/>
      <stop offset="1" stop-color="#FF7A12"/>
    </linearGradient>
    <linearGradient id="hot3" gradientUnits="userSpaceOnUse" x1="0" y1="{CY - half_h - stroke / 2}" x2="0" y2="{CY + half_h + stroke / 2}">
      <stop offset="0" stop-color="#FFF0A8"/>
      <stop offset="1" stop-color="#FFC42A"/>
    </linearGradient>
    <clipPath id="clip"><path d="{body}"/></clipPath>
    <filter id="drop" x="-20%" y="-20%" width="140%" height="150%">
      <feGaussianBlur stdDeviation="18"/>
    </filter>
    <filter id="glow" x="-40%" y="-40%" width="180%" height="180%">
      <feGaussianBlur stdDeviation="34"/>
    </filter>
    {rim_mask(0)}
    {rim_mask(1)}
    {rim_mask(2)}
  </defs>

  <!-- shadow under the tile -->
  <path d="{body}" transform="translate(0 14)" fill="#000" opacity="0.38" filter="url(#drop)"/>

  <!-- the tile: dark glass, lit from above, warmed from within -->
  <path d="{body}" fill="url(#tile)"/>
  <g clip-path="url(#clip)">
    <rect width="{CANVAS}" height="{CANVAS}" fill="url(#ember)"/>
    <rect width="{CANVAS}" height="{CANVAS}" fill="url(#sheen)"/>

    <!-- the light the hot metal throws on the glass -->
    <g filter="url(#glow)" opacity="0.40" {line}>
      <path d="{chevrons[1]}" stroke="#FF7A12"/>
      <path d="{chevrons[2]}" stroke="#FFC42A"/>
    </g>

    <!-- Python's prompt as three overlapping layers, cool to hot -->
    {layer(0, "hot1", 0.74, 0.30)}
    {layer(1, "hot2", 0.84, 0.36)}
    {layer(2, "hot3", 0.96, 0.50)}

    <!-- rim light on the edge of the glass -->
    <path d="{body}" fill="none" stroke="url(#rim)" stroke-width="6"/>
  </g>
</svg>
"""


def render(svg: Path, size: int, png: Path) -> None:
    subprocess.run(
        ["rsvg-convert", "-w", str(size), "-h", str(size), str(svg), "-o", str(png)],
        check=True,
    )


def main() -> None:
    OUT.mkdir(exist_ok=True)
    svg = OUT / "icon.svg"
    svg.write_text(build_svg())

    master = OUT / "icon-1024.png"
    render(svg, 1024, master)
    # 256 px is what the app embeds for its window and Dock icon.
    render(svg, 256, OUT / "icon-256.png")

    img = Image.open(master).convert("RGBA")
    img.save(OUT / "icon.icns", sizes=[(s, s) for s in (16, 32, 64, 128, 256, 512, 1024)])
    print("wrote", ", ".join(sorted(p.name for p in OUT.iterdir())))


if __name__ == "__main__":
    main()
