#!/usr/bin/env python3
"""The app icon: a Barnsley fern, glowing green on dark green.

    python3 ios/icon/fern_icon.py ios/App/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png

Needs numpy and Pillow.  The picture is calculated at twice the size and
scaled down; the result is the same on every run (fixed seed).
"""
import math
import sys

import numpy as np
from PIL import Image, ImageChops, ImageFilter

OUT = 1024          # the icon's size
M = OUT * 2         # the size it is calculated at
WALKERS = 40000     # points followed at once
STEPS = 400         # steps of each (the first 20 are left out)

# Barnsley's four maps (a, b, c, d, e, f) and how often each is taken
MAPS = np.array([
    [0.00, 0.00, 0.00, 0.16, 0.0, 0.00],
    [0.85, 0.04, -0.04, 0.85, 0.0, 1.60],
    [0.20, -0.26, 0.23, 0.22, 0.0, 1.60],
    [-0.15, 0.28, 0.26, 0.24, 0.0, 0.44],
])
ODDS = np.cumsum([0.01, 0.85, 0.07, 0.07])


def fern_density():
    """How often each pixel is hit, the fern upright (stem at the bottom)."""
    rng = np.random.default_rng(3)
    x = np.zeros(WALKERS)
    y = np.zeros(WALKERS)
    acc = np.zeros((M, M))
    scale = M * 0.086                     # the fern is about 10 high
    for step in range(STEPS):
        m = MAPS[np.searchsorted(ODDS, rng.random(WALKERS)).clip(0, 3)]
        x, y = m[:, 0] * x + m[:, 1] * y + m[:, 4], m[:, 2] * x + m[:, 3] * y + m[:, 5]
        if step < 20:
            continue
        px = (M * 0.5 + x * scale).astype(int)
        py = (M * 0.93 - y * scale).astype(int)
        ok = (px >= 0) & (px < M) & (py >= 0) & (py < M)
        np.add.at(acc, (py[ok], px[ok]), 1)
    return acc


def ramp(stops, t):
    """Colours along a run of '#RRGGBB' stops for values 0..1."""
    s = np.array([[int(c[i:i + 2], 16) for i in (1, 3, 5)] for c in stops], float)
    t = np.clip(t, 0, 1) * (len(stops) - 1)
    i = np.minimum(t.astype(int), len(stops) - 2)
    f = (t - i)[..., None]
    return (s[i] * (1 - f) + s[i + 1] * f).astype("uint8")


def main(path):
    acc = fern_density()
    t = np.log1p(acc) / np.log1p(acc.max()) * 1.5
    fern = Image.fromarray(ramp(["#000000", "#1B8A4B", "#7FE36A", "#F2FFB4"], t))
    # leaning to the right, the tip towards the upper right corner
    fern = fern.rotate(-20, resample=Image.BICUBIC, center=(M * 0.5, M * 0.60), translate=(-M * 0.035, -M * 0.045))
    glow = fern.filter(ImageFilter.GaussianBlur(M / 160))
    halo = fern.filter(ImageFilter.GaussianBlur(M / 28)).point(lambda v: v // 3)
    fern = ImageChops.screen(ImageChops.screen(fern, glow), halo)
    # the ground: dark green, a little lighter behind the leaf
    yy, xx = np.mgrid[0:M, 0:M] / (M - 1)
    r = np.hypot(xx - 0.52, yy - 0.50) / 0.75
    ground = Image.fromarray(ramp(["#124A33", "#0A2E20", "#03120B"], r))
    icon = ImageChops.screen(ground, fern).resize((OUT, OUT), Image.LANCZOS)
    icon.save(path)
    print(path)


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "AppIcon-1024.png")
