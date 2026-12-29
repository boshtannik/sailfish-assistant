#!/usr/bin/env python3
"""Sailfish Assistant launcher icons: standard Sailfish leaf + random gradient + AI spark glyph.

The Sailfish leaf silhouette is the shared standard shape used by our other
apps; each build picks a random gradient palette and seed, while the white
glyph is the AI spark symbol (a large four-point sparkle plus a small one).

    python3 tools/gen-icon.py --final             # random seed/gradient each run
    python3 tools/gen-icon.py --final --seed 123  # reproducible variant

Outputs ``icons/<size>/harbour-sailfish-assistant.png`` for the standard
Sailfish icon sizes and ``harbour-sailfish-assistant.svg``.
"""

import argparse
import math
import random
import secrets
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

SIZES = (86, 108, 128, 172)
ROOT = Path(__file__).resolve().parent.parent
ICON_NAME = "harbour-sailfish-assistant"

# Diagonal gradient pairs shared with our other harbour-* apps.
PALETTES = [
    ("#a3e635", "#0d9488"),
    ("#2d18b4", "#d610e5"),
    ("#2563eb", "#4f46e5"),
    ("#0891b2", "#0e7490"),
    ("#7c3aed", "#be185d"),
    ("#0f766e", "#065f46"),
    ("#b45309", "#9a3412"),
    ("#1d4ed8", "#0f172a"),
]

# Exact Sailfish silhouette from harbour-opencode.svg (86x86 viewBox).
LEAF_PATH = [
    ("M", (84.277, 0.4)),
    ("L", (43, 0.4)),
    ("C", ((43, 0.4), (19.417, 0.4), (0.3, 19.466), (0.3, 42.995))),
    ("L", (0.3, 84.18)),
    ("C", ((0.3, 84.18), (0.3, 84.964), (0.937, 85.6), (1.723, 85.6))),
    ("L", (43, 85.6)),
    ("C", ((43, 85.6), (66.583, 85.6), (85.7, 66.524), (85.7, 42.994))),
    ("L", (85.7, 1.82)),
    ("C", ((85.7, 1.82), (85.7, 1.035), (85.063, 0.4), (84.277, 0.4))),
]

# AI spark: large sparkle + small companion sparkle (both white), in 86-unit view coords.
MAIN_SPARK = (38.3, 46.0, 21.0, 3.0)
SMALL_SPARK = (60.9, 24.6, 9.0, 1.4)


def bezier(p0, p1, p2, p3, steps=48):
    for i in range(1, steps + 1):
        t = i / steps
        u = 1 - t
        yield (
            u**3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t**3 * p3[0],
            u**3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t**3 * p3[1],
        )


def leaf_mask(size: int) -> Image.Image:
    scale = size / 86
    points = []
    for kind, value in LEAF_PATH:
        if kind in ("M", "L"):
            points.append(value)
        else:
            points.extend(bezier(*value))
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).polygon(
        [(round(x * scale), round(y * scale)) for x, y in points], fill=255
    )
    return mask


def diagonal_gradient(size: int, top: str, bottom: str) -> Image.Image:
    c1 = np.array([int(top[i : i + 2], 16) for i in (1, 3, 5)], dtype=np.float32)
    c2 = np.array([int(bottom[i : i + 2], 16) for i in (1, 3, 5)], dtype=np.float32)
    axis = np.linspace(0, 1, size, dtype=np.float32)
    t = ((axis[:, None] + axis[None, :]) / 2)[..., None]
    pixels = (c1[None, None, :] * (1 - t) + c2[None, None, :] * t).clip(0, 255)
    return Image.fromarray(pixels.astype(np.uint8), "RGB")


def sparkle_polygon(cx: float, cy: float, outer: float, inner: float, steps: int = 20):
    """Four-point sparkle with concave sides built from quadratic curves."""
    points = []
    for k in range(4):
        a0 = -math.pi / 2 + k * math.pi / 2
        a1 = a0 + math.pi / 2
        am = a0 + math.pi / 4
        p0 = (cx + outer * math.cos(a0), cy + outer * math.sin(a0))
        p1 = (cx + outer * math.cos(a1), cy + outer * math.sin(a1))
        ctrl = (cx + inner * math.cos(am), cy + inner * math.sin(am))
        for i in range(steps):
            t = i / steps
            u = 1 - t
            points.append(
                (
                    u * u * p0[0] + 2 * u * t * ctrl[0] + t * t * p1[0],
                    u * u * p0[1] + 2 * u * t * ctrl[1] + t * t * p1[1],
                )
            )
    return points


def sparkle_svg_path(cx: float, cy: float, outer: float, inner: float) -> str:
    tips = []
    for k in range(4):
        angle = -math.pi / 2 + k * math.pi / 2
        tips.append((cx + outer * math.cos(angle), cy + outer * math.sin(angle)))
    parts = []
    for k in range(4):
        a0 = -math.pi / 2 + k * math.pi / 2
        am = a0 + math.pi / 4
        ctrl = (cx + inner * math.cos(am), cy + inner * math.sin(am))
        tip = tips[(k + 1) % 4]
        cmd = "M" if k == 0 else "Q"
        if k == 0:
            start = tips[0]
            parts.append(
                f"M{start[0]:.3f},{start[1]:.3f} Q{ctrl[0]:.3f},{ctrl[1]:.3f} {tip[0]:.3f},{tip[1]:.3f}"
            )
        else:
            parts.append(f"Q{ctrl[0]:.3f},{ctrl[1]:.3f} {tip[0]:.3f},{tip[1]:.3f}")
    return " ".join(parts) + " Z"


def draw_sparks(draw: ImageDraw.ImageDraw, view_size: int):
    scale = view_size / 86.0
    for cx, cy, outer, inner in (MAIN_SPARK, SMALL_SPARK):
        points = sparkle_polygon(
            cx * scale, cy * scale, outer * scale, inner * scale
        )
        draw.polygon(points, fill="white")


def make(size: int, top: str, bottom: str) -> Image.Image:
    scale = 4
    hi = size * scale
    icon = Image.new("RGBA", (hi, hi), (0, 0, 0, 0))
    icon.paste(diagonal_gradient(hi, top, bottom), (0, 0), leaf_mask(hi))
    draw_sparks(ImageDraw.Draw(icon), hi)
    return icon.resize((size, size), Image.Resampling.LANCZOS)


def build_svg(top: str, bottom: str) -> str:
    main = sparkle_svg_path(*MAIN_SPARK)
    small = sparkle_svg_path(*SMALL_SPARK)
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="86" height="86" viewBox="0 0 86 86">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="86" y2="86" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="{top}"/>
      <stop offset="1" stop-color="{bottom}"/>
    </linearGradient>
  </defs>
  <path d="M84.277,0.4H43c-23.583,0,-42.7,19.066,-42.7,42.595V84.18c0,0.784,0.637,1.42,1.423,1.42H43c23.583,0,42.7,-19.076,42.7,-42.606V1.82c0,-0.785,-0.637,-1.42,-1.423,-1.42z" fill="url(#bg)"/>
  <g fill="#ffffff">
    <path d="{main}"/>
    <path d="{small}"/>
  </g>
</svg>
'''


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--final", action="store_true", help="write the shipping icon")
    parser.add_argument(
        "--seed",
        type=int,
        default=None,
        help="palette seed; omitted = random gradient per build",
    )
    args = parser.parse_args()
    if not args.final:
        parser.error("pass --final")

    seed = args.seed if args.seed is not None else secrets.randbelow(2**31 - 1) + 1
    top, bottom = random.Random(seed).choice(PALETTES)
    print(f"icon seed: {seed}  gradient: {top} -> {bottom}")

    svg_path = ROOT / f"{ICON_NAME}.svg"
    svg_path.write_text(build_svg(top, bottom), encoding="utf-8")
    print(svg_path)

    for size in SIZES:
        target = ROOT / "icons" / f"{size}x{size}" / f"{ICON_NAME}.png"
        target.parent.mkdir(parents=True, exist_ok=True)
        make(size, top, bottom).save(target)
        print(target)


if __name__ == "__main__":
    main()
