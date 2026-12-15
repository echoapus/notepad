#!/usr/bin/env python3
"""
App icon generator for HamsterNut (cross-platform Markdown note-taking app for
macOS, iOS, and Windows).

Design (Warm Flat-Modern Illustration):
  - Warm vanilla-cream to soft honey-apricot vertical tile gradient
    (#FFF7E8 -> #F5D49E) with a subtle luminous center glow.
  - Plump, friendly golden-amber hamster peeking over and cradling a roasted
    chestnut acorn/hazelnut:
      * Chubby pear-rounded head with rich golden-caramel fur (#F2A244 ->
        #E0842A) framing the full silhouette so the shape stays bold on light
        backgrounds, paired with small tucked ears (#D67D2A outer, #F4AD94
        warm peach inner).
      * Puffed warm-cream cheek pouches and muzzle (#FFF6E8) with soft rosy
        apricot blushes (#F4987E), wide-set glossy espresso dot eyes (#361F12
        with crisp white catchlights), a rounded terracotta-rose nose
        (#CA6250), and a gentle "w" smile (#5C341C).
      * Two chubby cream-peach paws (#FCE0BC) wrapping around the shoulders of
        the nut.
  - Plump roasted-chestnut acorn/hazelnut (#C27230 -> #9C5220 body, #804822 ->
    #623416 domed cap with subtle diagonal crosshatch texture and short curved
    stem) stamped with a bold warm-cream Markdown "#" mark (#FFF7EA) centered
    on the nut belly.
  - Dedicated simplified variants for small sizes:
      * 32x32 and 24x24 ("medium"): larger hero, bolder solid dot eyes, no cap
        crosshatch or stem, chunky simplified "#".
      * 16x16 ("small"): bold golden hamster face (ears, cream cheeks, large
        dot eyes, nose) paired with a clean high-contrast chestnut acorn
        silhouette (no mouth, paws, or "#" clutter).

Outputs (relative to repo root):
  - resources/app-icon-design.png                               (1024x1024 RGBA)
  - resources/AppIcons.xcassets/AppIcon.appiconset/ios-1024.png (1024x1024 RGB, opaque, full-bleed)
  - resources/AppIcons.xcassets/AppIcon.appiconset/mac-{16,32,64,128,256,512,1024}.png (RGBA)
  - apps/windows/src-tauri/icons/icon.ico                       (multi-size ICO: 16,24,32,48,64,128,256)

How to regenerate (from repo root):
  python3 resources/icon/make_icon.py

Requirements: Python 3 + Pillow 12 (PIL). No external fonts or extra packages.
Peak memory stays well under 400 MB (2x supersampling max, intermediates freed).
"""

from __future__ import annotations

import gc
import math
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFilter

# ---------------------------------------------------------------------------
# Paths
# ---------------------------------------------------------------------------

REPO_ROOT = Path(__file__).resolve().parents[2]
RESOURCES_DIR = REPO_ROOT / "resources"
APPICONSET_DIR = RESOURCES_DIR / "AppIcons.xcassets" / "AppIcon.appiconset"
DESIGN_PREVIEW_PATH = RESOURCES_DIR / "app-icon-design.png"
WINDOWS_ICO_PATH = REPO_ROOT / "apps" / "windows" / "src-tauri" / "icons" / "icon.ico"

# ---------------------------------------------------------------------------
# HamsterNut Warm Palette
# ---------------------------------------------------------------------------

# Background tile (warm vanilla cream -> soft honey-apricot)
BG_TOP = (255, 247, 232)             # #FFF7E8
BG_BOTTOM = (245, 212, 158)          # #F5D49E
BG_GLOW_RGB = (255, 253, 247)        # #FFFDF7 — subtle radial center lift
TILE_RIM_STROKE = (120, 72, 32, 34)  # crisp warm hairline on light wallpapers
TILE_SHADOW_RGB = (78, 44, 18)       # #4E2C12 — warm espresso drop shadow

# Hamster fur & facial features
FUR_TOP = (242, 162, 68)             # #F2A244 — sunlit golden-honey fur
FUR_BOTTOM = (224, 132, 42)          # #E0842A — rich golden-caramel fur
FUR_SHINE_RGB = (252, 206, 136)      # #FCCE88 — soft crown highlight
EAR_OUTER = (214, 125, 42, 255)      # #D67D2A — slightly deeper caramel ear
EAR_INNER = (244, 173, 148, 255)     # #F4AD94 — soft warm peach inner ear
CREAM_FUR = (255, 246, 232, 255)     # #FFF6E8 — puffed cream cheeks & muzzle
BLUSH_RGB = (244, 152, 126)          # #F4987E — rosy apricot cheek blush
EYE_DARK = (54, 31, 18, 255)         # #361F12 — deep warm espresso eyes
EYE_SHINE = (255, 255, 255, 255)     # #FFFFFF — crisp catchlight
NOSE_COLOR = (202, 98, 80, 255)      # #CA6250 — warm terracotta-rose nose
NOSE_SHINE_RGB = (240, 164, 148)     # #F0A494 — gentle nose sheen
MOUTH_COLOR = (92, 52, 28, 255)      # #5C341C — warm cocoa smile
PAW_FILL = (252, 224, 188, 255)      # #FCE0BC — warm cream-peach paws
PAW_TOE_RGB = (204, 140, 88)         # #CC8C58 — subtle paw toe creases

# Acorn / Hazelnut & Markdown '#'
CAP_TOP = (128, 72, 34)              # #804822 — roasted walnut cap top
CAP_BOTTOM = (98, 52, 22)            # #623416 — deep espresso-chestnut cap
CAP_HATCH_RGB = (168, 106, 58)       # #A86A3A — subtle crosshatch lines
CAP_RIM_DARK_RGB = (64, 30, 10)      # #401E0A — bottom brim tonal rim
CAP_STEM = (114, 62, 28, 255)        # #723E1C — short rounded acorn stem
NUT_BODY_TOP = (194, 114, 48)        # #C27230 — warm amber-chestnut belly
NUT_BODY_BOTTOM = (156, 82, 32)      # #9C5220 — rich roasted hazelnut belly
NUT_SHINE_RGB = (224, 152, 86)       # #E09856 — soft left-flank sheen
HASH_CREAM = (255, 247, 234, 255)    # #FFF7EA — bold Markdown '#' emblem
HERO_SHADOW_RGB = (96, 52, 18)       # #603412 — warm contact & elevation shadow

# Platform grid & rendering settings (max 2x supersampling for <= 400 MB peak)
MAC_CANVAS = 1024
MAC_BODY_SIZE = 824
MAC_CORNER_RADIUS = 185
WIN_CORNER_RATIO = 185.0 / 1024.0
WIN_ICO_SIZES = [
    (16, 16),
    (24, 24),
    (32, 32),
    (48, 48),
    (64, 64),
    (128, 128),
    (256, 256),
]

SUPERSAMPLE = 2
SMALL_RENDER_PX = 256  # Clean anti-aliasing for 16/24/32 px at < 1 MB RAM


# ---------------------------------------------------------------------------
# Drawing & Compositing Primitives
# ---------------------------------------------------------------------------


def make_vertical_gradient(
    width: int,
    height: int,
    top_rgb: tuple[int, int, int],
    bottom_rgb: tuple[int, int, int],
    y_start: float = 0.0,
    y_end: float | None = None,
) -> Image.Image:
    """Create a smooth vertical RGBA gradient using a 1xH strip stretched to WxH."""
    strip = Image.new("RGBA", (1, height))
    pixels = strip.load()
    end = float(height - 1) if y_end is None else y_end
    span = max(end - y_start, 1.0)
    for y in range(height):
        t = min(1.0, max(0.0, (y - y_start) / span))
        r = round(top_rgb[0] + (bottom_rgb[0] - top_rgb[0]) * t)
        g = round(top_rgb[1] + (bottom_rgb[1] - top_rgb[1]) * t)
        b = round(top_rgb[2] + (bottom_rgb[2] - top_rgb[2]) * t)
        pixels[0, y] = (r, g, b, 255)
    return strip.resize((width, height), Image.Resampling.NEAREST)


def make_radial_glow(
    width: int,
    height: int,
    cx_norm: float,
    cy_norm: float,
    radius_norm: float,
    rgb: tuple[int, int, int],
    max_opacity: float,
) -> Image.Image:
    """Create a soft radial spotlight layer computed at 128x128 and upscaled."""
    grid = 128
    alpha_small = Image.new("L", (grid, grid), 0)
    px = alpha_small.load()
    cx = cx_norm * grid
    cy = cy_norm * grid
    r = max(radius_norm * grid, 1.0)
    for y in range(grid):
        dy = y + 0.5 - cy
        for x in range(grid):
            dx = x + 0.5 - cx
            d = math.hypot(dx, dy) / r
            if d < 1.0:
                falloff = (1.0 - d * d) ** 2
                px[x, y] = round(255.0 * max_opacity * falloff)
    alpha = alpha_small.resize((width, height), Image.Resampling.BILINEAR)
    del alpha_small
    glow = Image.new("RGBA", (width, height), (*rgb, 255))
    glow.putalpha(alpha)
    del alpha
    return glow


def composite_mask_tint(
    canvas: Image.Image,
    mask: Image.Image,
    rgb: tuple[int, int, int],
    opacity: float,
    clip_mask: Image.Image | None = None,
) -> None:
    """Alpha-composite a uniform-opacity tinted L mask onto canvas in-place."""
    alpha = mask.point(lambda p: round(p * opacity))
    if clip_mask is not None:
        alpha = ImageChops.multiply(alpha, clip_mask)
    overlay = Image.new("RGBA", canvas.size, (*rgb, 255))
    overlay.putalpha(alpha)
    del alpha
    canvas.alpha_composite(overlay)
    del overlay


def composite_shadow(
    canvas: Image.Image,
    shape_mask: Image.Image,
    offset: tuple[float, float],
    blur_radius: float,
    color_rgb: tuple[int, int, int],
    opacity: float,
    clip_mask: Image.Image | None = None,
) -> None:
    """Composite a soft elevation shadow onto canvas in-place.

    Blurs at half resolution when width >= 2048 to stay fast and memory-light.
    """
    w, h = canvas.size
    scale = 2 if w >= 2048 else 1
    sw, sh = w // scale, h // scale

    small = (
        shape_mask.resize((sw, sh), Image.Resampling.BILINEAR)
        if scale > 1
        else shape_mask.copy()
    )
    dx = round(offset[0] / scale)
    dy = round(offset[1] / scale)
    shifted = ImageChops.offset(small, dx, dy)
    # Clear wrapped edges introduced by ImageChops.offset
    clear_draw = ImageDraw.Draw(shifted)
    if dx > 0:
        clear_draw.rectangle([0, 0, dx - 1, sh - 1], fill=0)
    elif dx < 0:
        clear_draw.rectangle([sw + dx, 0, sw - 1, sh - 1], fill=0)
    if dy > 0:
        clear_draw.rectangle([0, 0, sw - 1, dy - 1], fill=0)
    elif dy < 0:
        clear_draw.rectangle([0, sh + dy, sw - 1, sh - 1], fill=0)
    del small

    blurred = shifted.filter(ImageFilter.GaussianBlur(radius=blur_radius / scale))
    del shifted

    if scale > 1:
        alpha = blurred.resize((w, h), Image.Resampling.BILINEAR)
        del blurred
    else:
        alpha = blurred

    composite_mask_tint(canvas, alpha, color_rgb, opacity, clip_mask=clip_mask)
    del alpha


def composite_rounded_outline(
    canvas: Image.Image,
    box: list[float],
    radius: float,
    outline: tuple[int, int, int, int],
    width: float,
) -> None:
    """Alpha-composite a uniform, artifact-free inner rounded-rectangle stroke."""
    outer = Image.new("L", canvas.size, 0)
    ImageDraw.Draw(outer).rounded_rectangle(box, radius=radius, fill=255)
    inner = Image.new("L", canvas.size, 0)
    inset_box = [box[0] + width, box[1] + width, box[2] - width, box[3] - width]
    ImageDraw.Draw(inner).rounded_rectangle(
        inset_box, radius=max(0.0, radius - width), fill=255
    )
    ring = ImageChops.subtract(outer, inner)
    del outer, inner

    composite_mask_tint(canvas, ring, outline[:3], outline[3] / 255.0)
    del ring


def draw_capsule(
    draw: ImageDraw.ImageDraw,
    p1: tuple[float, float],
    p2: tuple[float, float],
    thickness: float,
    fill: int | tuple[int, int, int, int],
) -> None:
    """Draw a smooth anti-aliased rounded-cap line segment (capsule)."""
    x1, y1 = p1
    x2, y2 = p2
    r = thickness / 2.0
    dx = x2 - x1
    dy = y2 - y1
    length = math.hypot(dx, dy)
    if length < 1e-6:
        draw.ellipse([x1 - r, y1 - r, x1 + r, y1 + r], fill=fill)
        return
    nx = -dy / length * r
    ny = dx / length * r
    quad = [
        (x1 + nx, y1 + ny),
        (x2 + nx, y2 + ny),
        (x2 - nx, y2 - ny),
        (x1 - nx, y1 - ny),
    ]
    draw.polygon(quad, fill=fill)
    draw.ellipse([x1 - r, y1 - r, x1 + r, y1 + r], fill=fill)
    draw.ellipse([x2 - r, y2 - r, x2 + r, y2 + r], fill=fill)


def draw_quad_bezier(
    draw: ImageDraw.ImageDraw,
    p0: tuple[float, float],
    p1: tuple[float, float],
    p2: tuple[float, float],
    thickness: float,
    fill: int | tuple[int, int, int, int],
    steps: int = 24,
) -> None:
    """Stroke a quadratic Bezier curve with rounded-cap capsules."""
    prev = p0
    for i in range(1, steps + 1):
        t = i / steps
        u = 1.0 - t
        x = u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0]
        y = u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1]
        curr = (x, y)
        draw_capsule(draw, prev, curr, thickness, fill)
        prev = curr


def draw_rounded_triangle(
    draw: ImageDraw.ImageDraw,
    p1: tuple[float, float],
    p2: tuple[float, float],
    p3: tuple[float, float],
    corner_diameter: float,
    fill: int | tuple[int, int, int, int],
) -> None:
    """Draw a smooth rounded-corner triangle via three capsules plus core fill."""
    draw.polygon([p1, p2, p3], fill=fill)
    draw_capsule(draw, p1, p2, corner_diameter, fill)
    draw_capsule(draw, p2, p3, corner_diameter, fill)
    draw_capsule(draw, p3, p1, corner_diameter, fill)


def draw_hash_mark(
    draw: ImageDraw.ImageDraw,
    cx: float,
    cy: float,
    height: float,
    thickness: float,
    fill: int | tuple[int, int, int, int],
    slant_ratio: float = 0.14,
    v_sep_ratio: float = 0.225,
    h_sep_ratio: float = 0.19,
) -> None:
    """Draw a crisp geometric Markdown '#' symbol with symmetric overhangs."""
    half_h = height / 2.0
    width = height * 0.96
    half_w = width / 2.0

    # Vertical strokes (slanted rightward at top)
    v_dx = half_h * slant_ratio
    v_sep = width * v_sep_ratio
    for sign in (-1.0, 1.0):
        vx = cx + sign * v_sep
        p_top = (vx + v_dx, cy - half_h + thickness / 2.0)
        p_bot = (vx - v_dx, cy + half_h - thickness / 2.0)
        draw_capsule(draw, p_top, p_bot, thickness, fill)

    # Horizontal strokes (shifted proportionally to slant so overhangs match)
    h_sep = height * h_sep_ratio
    for sign in (-1.0, 1.0):
        hy = cy + sign * h_sep
        shift_x = -(sign * h_sep) * slant_ratio
        p_left = (cx + shift_x - half_w + thickness / 2.0, hy)
        p_right = (cx + shift_x + half_w - thickness / 2.0, hy)
        draw_capsule(draw, p_left, p_right, thickness, fill)


# ---------------------------------------------------------------------------
# Parametric Character & Acorn Silhouettes (in 0..1024 coords, scaled by `s`)
# ---------------------------------------------------------------------------


def hamster_head_points(
    cx: float,
    cy: float,
    rx: float,
    ry: float,
    steps: int = 128,
) -> list[tuple[float, float]]:
    """Build a smooth C-infinity chubby hamster head contour (wider at cheeks)."""
    pts: list[tuple[float, float]] = []
    for i in range(steps):
        t = 2.0 * math.pi * i / steps
        c = math.cos(t)
        s = math.sin(t)
        cheek_bulge = (
            1.0
            + 0.088 * math.exp(-(((s - 0.28) / 0.48) ** 2))
            - 0.072 * math.exp(-(((s + 0.85) / 0.55) ** 2))
        )
        pts.append((cx + rx * c * cheek_bulge, cy + ry * s))
    return pts


def acorn_body_points(
    cx: float,
    top_y: float,
    half_w: float,
    body_h: float,
    tip_extra: float,
    steps: int = 48,
) -> list[tuple[float, float]]:
    """Build a plump hazelnut/acorn body contour tapering to a soft rounded tip."""
    pts: list[tuple[float, float]] = []
    # Right side: top-right shoulder down to bottom tip
    for i in range(steps + 1):
        theta = (math.pi / 2.0) * (i / steps)
        c = max(0.0, math.cos(theta))
        s = max(0.0, math.sin(theta))
        x = cx + half_w * (c ** 0.88)
        y = top_y + body_h * (s ** 1.05) + tip_extra * (s ** 8)
        pts.append((x, y))
    # Left side: bottom tip back up to top-left shoulder
    for i in range(1, steps + 1):
        theta = (math.pi / 2.0) * (1.0 - i / steps)
        c = max(0.0, math.cos(theta))
        s = max(0.0, math.sin(theta))
        x = cx - half_w * (c ** 0.88)
        y = top_y + body_h * (s ** 1.05) + tip_extra * (s ** 8)
        pts.append((x, y))
    return pts


def acorn_cap_points(
    cx: float,
    top_y: float,
    brim_y: float,
    half_w: float,
    corner_r: float,
    sag: float,
) -> list[tuple[float, float]]:
    """Build a domed acorn cap with softly rounded brim corners and curved base."""
    pts: list[tuple[float, float]] = []
    arch_h = brim_y - top_y
    left_cx = cx - half_w + corner_r
    right_cx = cx + half_w - corner_r

    # Top dome from left corner to right corner
    dome_steps = 64
    for i in range(dome_steps + 1):
        t = math.pi * (1.0 - i / dome_steps)
        x = cx + half_w * math.cos(t)
        y = brim_y - arch_h * (max(0.0, math.sin(t)) ** 0.85)
        pts.append((x, y))

    # Right rounded brim corner
    corner_steps = 16
    for i in range(1, corner_steps + 1):
        t = (math.pi / 2.0) * (i / corner_steps)
        pts.append((right_cx + corner_r * math.cos(t), brim_y + corner_r * math.sin(t)))

    # Gently curved bottom brim (right -> left)
    brim_steps = 48
    span = half_w - corner_r
    for i in range(1, brim_steps + 1):
        u = 1.0 - 2.0 * (i / brim_steps)
        x = cx + span * u
        y = (brim_y + corner_r) + sag * (1.0 - u * u)
        pts.append((x, y))

    # Left rounded brim corner (closes back onto first dome point)
    for i in range(1, corner_steps):
        t = (math.pi / 2.0) + (math.pi / 2.0) * (i / corner_steps)
        pts.append((left_cx + corner_r * math.cos(t), brim_y + corner_r * math.sin(t)))

    return pts


def rotated_ellipse_points(
    cx: float,
    cy: float,
    rx: float,
    ry: float,
    angle_deg: float,
    steps: int = 64,
) -> list[tuple[float, float]]:
    """Sample a rotated ellipse as a smooth polygon."""
    rad = math.radians(angle_deg)
    cos_a = math.cos(rad)
    sin_a = math.sin(rad)
    pts: list[tuple[float, float]] = []
    for i in range(steps):
        t = 2.0 * math.pi * i / steps
        ex = rx * math.cos(t)
        ey = ry * math.sin(t)
        pts.append((cx + ex * cos_a - ey * sin_a, cy + ex * sin_a + ey * cos_a))
    return pts


# ---------------------------------------------------------------------------
# Artwork Renderer (in normalized 0..1024 coordinates, scaled to size x size)
# ---------------------------------------------------------------------------


def render_artwork(size: int, detail: str = "full") -> Image.Image:
    """Render the full-bleed square HamsterNut artwork at `size x size`.

    detail:
      - "full":   1024 master (ears, fur gradient, cream cheeks, blush, dot eyes
                  with catchlights, nose, smile, textured acorn cap & stem,
                  roasted chestnut body with Markdown '#', gripping paws)
      - "medium": 32 / 24 px variant (larger hero, bold solid dot eyes, no cap
                  crosshatch or stem, chunky simplified '#')
      - "small":  16 px variant (bold golden hamster face + high-contrast
                  chestnut acorn silhouette, no mouth, paws, or '#')
    """
    s = size / 1024.0

    def sc(v: float) -> float:
        return v * s

    def circle_box(cx: float, cy: float, r: float) -> list[float]:
        return [sc(cx - r), sc(cy - r), sc(cx + r), sc(cy + r)]

    def oval_box(cx: float, cy: float, rx: float, ry: float) -> list[float]:
        return [sc(cx - rx), sc(cy - ry), sc(cx + rx), sc(cy + ry)]

    # --- Geometry presets by detail level ---
    if detail == "full":
        head_cx, head_cy, head_rx, head_ry = 512.0, 398.0, 304.0, 248.0
        ear_dx, ear_cy, ear_r, ear_in_dx, ear_in_cy, ear_in_r = 206.0, 206.0, 84.0, 196.0, 216.0, 50.0
        eye_dx, eye_cy, eye_r = 124.0, 336.0, 35.0
        cheek_dx, cheek_cy, cheek_rx, cheek_ry = 148.0, 480.0, 124.0, 92.0
        muzzle_cy, muzzle_rx, muzzle_ry = 462.0, 108.0, 82.0
        chin_cy, chin_rx, chin_ry = 536.0, 190.0, 80.0
        blush_dx, blush_cy, blush_rx, blush_ry = 198.0, 462.0, 40.0, 22.0
        cap_top, cap_brim, cap_hw, cap_cr, cap_sag = 526.0, 598.0, 216.0, 22.0, 14.0
        body_top, body_hw, body_h, body_tip = 590.0, 188.0, 300.0, 18.0
        paw_dx, paw_cy, paw_rx, paw_ry = 198.0, 646.0, 58.0, 40.0
    elif detail == "medium":
        head_cx, head_cy, head_rx, head_ry = 512.0, 392.0, 324.0, 262.0
        ear_dx, ear_cy, ear_r, ear_in_dx, ear_in_cy, ear_in_r = 220.0, 192.0, 92.0, 210.0, 202.0, 52.0
        eye_dx, eye_cy, eye_r = 132.0, 326.0, 42.0
        cheek_dx, cheek_cy, cheek_rx, cheek_ry = 154.0, 476.0, 132.0, 98.0
        muzzle_cy, muzzle_rx, muzzle_ry = 458.0, 116.0, 88.0
        chin_cy, chin_rx, chin_ry = 536.0, 200.0, 84.0
        blush_dx, blush_cy, blush_rx, blush_ry = 206.0, 460.0, 44.0, 24.0
        cap_top, cap_brim, cap_hw, cap_cr, cap_sag = 518.0, 596.0, 236.0, 24.0, 14.0
        body_top, body_hw, body_h, body_tip = 588.0, 206.0, 314.0, 20.0
        paw_dx, paw_cy, paw_rx, paw_ry = 214.0, 646.0, 62.0, 44.0
    else:  # small (16x16)
        head_cx, head_cy, head_rx, head_ry = 512.0, 386.0, 348.0, 278.0
        ear_dx, ear_cy, ear_r, ear_in_dx, ear_in_cy, ear_in_r = 234.0, 178.0, 102.0, 0.0, 0.0, 0.0
        eye_dx, eye_cy, eye_r = 144.0, 318.0, 54.0
        cheek_dx, cheek_cy, cheek_rx, cheek_ry = 162.0, 488.0, 142.0, 98.0
        muzzle_cy, muzzle_rx, muzzle_ry = 466.0, 124.0, 90.0
        chin_cy, chin_rx, chin_ry = 540.0, 215.0, 90.0
        blush_dx, blush_cy, blush_rx, blush_ry = 0.0, 0.0, 0.0, 0.0
        cap_top, cap_brim, cap_hw, cap_cr, cap_sag = 508.0, 596.0, 264.0, 26.0, 16.0
        body_top, body_hw, body_h, body_tip = 586.0, 230.0, 332.0, 20.0
        paw_dx, paw_cy, paw_rx, paw_ry = 0.0, 0.0, 0.0, 0.0

    # --- 1. Background gradient + warm center glow ---
    canvas = make_vertical_gradient(size, size, BG_TOP, BG_BOTTOM)
    if detail != "small":
        glow = make_radial_glow(size, size, 0.50, 0.38, 0.48, BG_GLOW_RGB, 0.42)
        canvas.alpha_composite(glow)
        del glow

    # --- 2. Precompute primary silhouette polygons & masks ---
    head_poly = hamster_head_points(sc(head_cx), sc(head_cy), sc(head_rx), sc(head_ry))
    body_poly = acorn_body_points(
        sc(512.0), sc(body_top), sc(body_hw), sc(body_h), sc(body_tip)
    )
    cap_poly = acorn_cap_points(
        sc(512.0), sc(cap_top), sc(cap_brim), sc(cap_hw), sc(cap_cr), sc(cap_sag)
    )

    head_mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(head_mask).polygon(head_poly, fill=255)

    body_mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(body_mask).polygon(body_poly, fill=255)

    cap_mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(cap_mask).polygon(cap_poly, fill=255)

    nut_mask = ImageChops.lighter(body_mask, cap_mask)
    if detail == "full":
        draw_capsule(
            ImageDraw.Draw(nut_mask),
            (sc(512.0), sc(532.0)),
            (sc(518.0), sc(506.0)),
            sc(24.0),
            255,
        )

    # Combined hero silhouette for grounded elevation shadow on the cream tile
    hero_mask = ImageChops.lighter(head_mask, nut_mask)
    hero_draw = ImageDraw.Draw(hero_mask)
    for sign in (-1.0, 1.0):
        hero_draw.ellipse(circle_box(512.0 + sign * ear_dx, ear_cy, ear_r), fill=255)
    if detail != "small":
        for sign, angle in ((-1.0, 18.0), (1.0, -18.0)):
            paw_poly = rotated_ellipse_points(
                sc(512.0 + sign * paw_dx), sc(paw_cy), sc(paw_rx), sc(paw_ry), angle
            )
            hero_draw.polygon(paw_poly, fill=255)

    # Soft grounded drop shadow behind entire hamster + nut
    composite_shadow(
        canvas,
        hero_mask,
        offset=(0.0, sc(22.0)),
        blur_radius=sc(28.0),
        color_rgb=HERO_SHADOW_RGB,
        opacity=0.20,
    )
    composite_shadow(
        canvas,
        hero_mask,
        offset=(0.0, sc(7.0)),
        blur_radius=sc(10.0),
        color_rgb=HERO_SHADOW_RGB,
        opacity=0.10,
    )
    del hero_mask

    # --- 3. Hamster ears (behind head) ---
    ears_layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ears_draw = ImageDraw.Draw(ears_layer)
    for sign in (-1.0, 1.0):
        ears_draw.ellipse(
            circle_box(512.0 + sign * ear_dx, ear_cy, ear_r), fill=EAR_OUTER
        )
        if ear_in_r > 0.0:
            ears_draw.ellipse(
                circle_box(512.0 + sign * ear_in_dx, ear_in_cy, ear_in_r),
                fill=EAR_INNER,
            )
    canvas.alpha_composite(ears_layer)
    del ears_layer

    # --- 4. Hamster head (golden fur gradient + cream cheeks + facial features) ---
    head_layer = make_vertical_gradient(
        size,
        size,
        FUR_TOP,
        FUR_BOTTOM,
        y_start=sc(head_cy - head_ry),
        y_end=sc(head_cy + head_ry),
    )

    # Subtle crown highlight (full detail only)
    if detail == "full":
        shine_mask = Image.new("L", (size, size), 0)
        ImageDraw.Draw(shine_mask).ellipse(oval_box(512.0, 214.0, 146.0, 48.0), fill=255)
        composite_mask_tint(
            head_layer, shine_mask, FUR_SHINE_RGB, 0.30, clip_mask=head_mask
        )
        del shine_mask

    # Cream cheek pouches & muzzle (opaque cream clipped cleanly to head_mask)
    head_draw = ImageDraw.Draw(head_layer)
    for sign in (-1.0, 1.0):
        head_draw.ellipse(
            oval_box(512.0 + sign * cheek_dx, cheek_cy, cheek_rx, cheek_ry),
            fill=CREAM_FUR,
        )
    head_draw.ellipse(oval_box(512.0, muzzle_cy, muzzle_rx, muzzle_ry), fill=CREAM_FUR)
    head_draw.ellipse(oval_box(512.0, chin_cy, chin_rx, chin_ry), fill=CREAM_FUR)

    # Soft rosy cheek blushes (uniform tinted mask, zero RGBA overwrite holes)
    if blush_rx > 0.0:
        blush_mask = Image.new("L", (size, size), 0)
        blush_draw = ImageDraw.Draw(blush_mask)
        for sign in (-1.0, 1.0):
            blush_draw.ellipse(
                oval_box(512.0 + sign * blush_dx, blush_cy, blush_rx, blush_ry),
                fill=255,
            )
        composite_mask_tint(
            head_layer, blush_mask, BLUSH_RGB, 0.62, clip_mask=head_mask
        )
        del blush_mask

    # Eyes, nose, and happy 'w' smile
    head_draw = ImageDraw.Draw(head_layer)
    for sign in (-1.0, 1.0):
        ex = 512.0 + sign * eye_dx
        head_draw.ellipse(circle_box(ex, eye_cy, eye_r), fill=EYE_DARK)
        if detail == "full":
            head_draw.ellipse(
                circle_box(ex - 11.0, eye_cy - 11.0, 12.0), fill=EYE_SHINE
            )

    if detail == "full":
        draw_rounded_triangle(
            head_draw,
            (sc(495.0), sc(398.0)),
            (sc(529.0), sc(398.0)),
            (sc(512.0), sc(416.0)),
            sc(20.0),
            NOSE_COLOR,
        )
        nose_shine = Image.new("L", (size, size), 0)
        ImageDraw.Draw(nose_shine).ellipse(
            [sc(497.0), sc(393.0), sc(515.0), sc(402.0)], fill=255
        )
        composite_mask_tint(head_layer, nose_shine, NOSE_SHINE_RGB, 0.65)
        del nose_shine

        head_draw = ImageDraw.Draw(head_layer)
        draw_capsule(
            head_draw, (sc(512.0), sc(424.0)), (sc(512.0), sc(439.0)), sc(12.0), MOUTH_COLOR
        )
        draw_quad_bezier(
            head_draw,
            (sc(512.0), sc(439.0)),
            (sc(490.0), sc(466.0)),
            (sc(460.0), sc(448.0)),
            sc(12.0),
            MOUTH_COLOR,
        )
        draw_quad_bezier(
            head_draw,
            (sc(512.0), sc(439.0)),
            (sc(534.0), sc(466.0)),
            (sc(564.0), sc(448.0)),
            sc(12.0),
            MOUTH_COLOR,
        )
    elif detail == "medium":
        draw_rounded_triangle(
            head_draw,
            (sc(492.0), sc(390.0)),
            (sc(532.0), sc(390.0)),
            (sc(512.0), sc(412.0)),
            sc(24.0),
            NOSE_COLOR,
        )
        draw_capsule(
            head_draw, (sc(512.0), sc(422.0)), (sc(512.0), sc(438.0)), sc(16.0), MOUTH_COLOR
        )
        draw_quad_bezier(
            head_draw,
            (sc(512.0), sc(438.0)),
            (sc(486.0), sc(468.0)),
            (sc(454.0), sc(448.0)),
            sc(16.0),
            MOUTH_COLOR,
        )
        draw_quad_bezier(
            head_draw,
            (sc(512.0), sc(438.0)),
            (sc(538.0), sc(468.0)),
            (sc(570.0), sc(448.0)),
            sc(16.0),
            MOUTH_COLOR,
        )
    else:  # small (16x16): clean bold oval nose, no tiny mouth line
        head_draw.ellipse(oval_box(512.0, 406.0, 40.0, 30.0), fill=NOSE_COLOR)

    # Clip finished head to head_mask and composite onto canvas
    head_layer.putalpha(head_mask)
    canvas.alpha_composite(head_layer)
    del head_layer

    # Soft shadow cast by the acorn onto the hamster's lower cheeks
    composite_shadow(
        canvas,
        nut_mask,
        offset=(0.0, sc(10.0)),
        blur_radius=sc(18.0),
        color_rgb=HERO_SHADOW_RGB,
        opacity=0.22,
        clip_mask=head_mask,
    )
    del head_mask

    # --- 5. Acorn / Hazelnut body + Markdown '#' emblem ---
    body_layer = make_vertical_gradient(
        size,
        size,
        NUT_BODY_TOP,
        NUT_BODY_BOTTOM,
        y_start=sc(body_top),
        y_end=sc(body_top + body_h + body_tip),
    )

    # Subtle glossy left-flank sheen (full detail only)
    if detail == "full":
        flank_mask = Image.new("L", (size, size), 0)
        flank_draw = ImageDraw.Draw(flank_mask)
        draw_quad_bezier(
            flank_draw,
            (sc(378.0), sc(654.0)),
            (sc(368.0), sc(722.0)),
            (sc(402.0), sc(792.0)),
            sc(22.0),
            255,
            steps=20,
        )
        composite_mask_tint(
            body_layer, flank_mask, NUT_SHINE_RGB, 0.34, clip_mask=body_mask
        )
        del flank_mask

    # Shadow cast by the acorn cap onto the top of the nut body
    composite_shadow(
        body_layer,
        cap_mask,
        offset=(0.0, sc(12.0)),
        blur_radius=sc(14.0),
        color_rgb=CAP_RIM_DARK_RGB,
        opacity=0.28,
        clip_mask=body_mask,
    )

    # Bold warm-cream Markdown '#' mark on the nut belly (full & medium)
    if detail == "full":
        hash_mask = Image.new("L", (size, size), 0)
        draw_hash_mark(
            ImageDraw.Draw(hash_mask),
            cx=sc(512.0),
            cy=sc(754.0),
            height=sc(154.0),
            thickness=sc(28.0),
            fill=255,
            slant_ratio=0.14,
            v_sep_ratio=0.225,
            h_sep_ratio=0.19,
        )
        composite_shadow(
            body_layer,
            hash_mask,
            offset=(0.0, sc(5.0)),
            blur_radius=sc(6.0),
            color_rgb=CAP_RIM_DARK_RGB,
            opacity=0.24,
            clip_mask=body_mask,
        )
        composite_mask_tint(
            body_layer, hash_mask, HASH_CREAM[:3], 1.0, clip_mask=body_mask
        )
        del hash_mask
    elif detail == "medium":
        body_draw = ImageDraw.Draw(body_layer)
        draw_hash_mark(
            body_draw,
            cx=sc(512.0),
            cy=sc(760.0),
            height=sc(176.0),
            thickness=sc(38.0),
            fill=HASH_CREAM,
            slant_ratio=0.08,
            v_sep_ratio=0.235,
            h_sep_ratio=0.205,
        )

    body_layer.putalpha(body_mask)
    canvas.alpha_composite(body_layer)
    del body_layer, body_mask

    # --- 6. Acorn stem (full only) + domed acorn cap ---
    if detail == "full":
        stem_layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        draw_capsule(
            ImageDraw.Draw(stem_layer),
            (sc(512.0), sc(532.0)),
            (sc(518.0), sc(506.0)),
            sc(24.0),
            CAP_STEM,
        )
        canvas.alpha_composite(stem_layer)
        del stem_layer

    cap_layer = make_vertical_gradient(
        size,
        size,
        CAP_TOP,
        CAP_BOTTOM,
        y_start=sc(cap_top),
        y_end=sc(cap_brim + cap_cr + cap_sag),
    )

    # Subtle diamond crosshatch texture clipped to acorn cap (full detail only)
    if detail == "full":
        hatch_mask = Image.new("L", (size, size), 0)
        hatch_draw = ImageDraw.Draw(hatch_mask)
        hatch_w = sc(5.5)
        for x0 in range(200, 840, 44):
            draw_capsule(
                hatch_draw,
                (sc(x0 - 110.0), sc(490.0)),
                (sc(x0 + 110.0), sc(710.0)),
                hatch_w,
                255,
            )
            draw_capsule(
                hatch_draw,
                (sc(x0 + 110.0), sc(490.0)),
                (sc(x0 - 110.0), sc(710.0)),
                hatch_w,
                255,
            )
        composite_mask_tint(
            cap_layer, hatch_mask, CAP_HATCH_RGB, 0.28, clip_mask=cap_mask
        )
        del hatch_mask

    # Crisp tonal darkening band along the curved bottom brim of the cap
    if detail != "small":
        shift_y = max(1, round(sc(18.0)))
        shifted_up = ImageChops.offset(cap_mask, 0, -shift_y)
        ImageDraw.Draw(shifted_up).rectangle(
            [0, size - shift_y, size - 1, size - 1], fill=0
        )
        brim_band = ImageChops.subtract(cap_mask, shifted_up)
        del shifted_up
        composite_mask_tint(
            cap_layer, brim_band, CAP_RIM_DARK_RGB, 0.28, clip_mask=cap_mask
        )
        del brim_band

    cap_layer.putalpha(cap_mask)
    canvas.alpha_composite(cap_layer)
    del cap_layer, cap_mask

    # --- 7. Hamster's chubby paws gripping the nut shoulders (full & medium) ---
    if detail != "small":
        paws_mask = Image.new("L", (size, size), 0)
        paws_mask_draw = ImageDraw.Draw(paws_mask)
        paw_specs = [
            (-1.0, 18.0),  # Left paw: outer wrist higher, fingertips angle slightly down-in
            (1.0, -18.0),  # Right paw: exact mirror
        ]
        paw_polys = []
        for sign, angle in paw_specs:
            poly = rotated_ellipse_points(
                sc(512.0 + sign * paw_dx), sc(paw_cy), sc(paw_rx), sc(paw_ry), angle
            )
            paw_polys.append((sign, angle, poly))
            paws_mask_draw.polygon(poly, fill=255)

        # Grounded shadow cast by the paws onto the nut
        composite_shadow(
            canvas,
            paws_mask,
            offset=(0.0, sc(8.0)),
            blur_radius=sc(10.0),
            color_rgb=CAP_RIM_DARK_RGB,
            opacity=0.28,
            clip_mask=nut_mask,
        )

        paws_layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        paws_draw = ImageDraw.Draw(paws_layer)
        for _, _, poly in paw_polys:
            paws_draw.polygon(poly, fill=PAW_FILL)

        # Subtle paw-toe crease ticks on inner fingertips (full detail only)
        if detail == "full":
            toe_mask = Image.new("L", (size, size), 0)
            toe_draw = ImageDraw.Draw(toe_mask)
            for sign, angle, _ in paw_polys:
                px_c = sc(512.0 + sign * paw_dx)
                py_c = sc(paw_cy)
                rad = math.radians(angle)
                cos_a = math.cos(rad)
                sin_a = math.sin(rad)
                inward = -sign  # +1 for left paw (inner is right), -1 for right paw
                for ey in (-11.0, 11.0):
                    ex1 = sc(inward * 32.0)
                    ex2 = sc(inward * 52.0)
                    ey_s = sc(ey)
                    q1 = (px_c + ex1 * cos_a - ey_s * sin_a, py_c + ex1 * sin_a + ey_s * cos_a)
                    q2 = (px_c + ex2 * cos_a - ey_s * sin_a, py_c + ex2 * sin_a + ey_s * cos_a)
                    draw_capsule(toe_draw, q1, q2, sc(5.5), 255)
            composite_mask_tint(
                paws_layer, toe_mask, PAW_TOE_RGB, 0.72, clip_mask=paws_mask
            )
            del toe_mask

        canvas.alpha_composite(paws_layer)
        del paws_layer, paws_mask

    del nut_mask
    return canvas


# ---------------------------------------------------------------------------
# Platform Icon Builders
# ---------------------------------------------------------------------------


def flatten_ios_icon(artwork_hi: Image.Image, output_size: int = 1024) -> Image.Image:
    """Build 1024x1024 full-bleed opaque RGB icon for iOS (no alpha channel)."""
    down = artwork_hi.resize((output_size, output_size), Image.Resampling.LANCZOS)
    rgb = Image.new("RGB", (output_size, output_size), BG_TOP)
    rgb.paste(down, (0, 0), down)
    del down
    return rgb


def make_windows_rounded_tile(artwork_hi: Image.Image) -> Image.Image:
    """Mask square artwork to a full-bleed rounded tile for Windows ICO."""
    w, h = artwork_hi.size
    radius = w * WIN_CORNER_RATIO
    box = [0, 0, w - 1, h - 1]

    tile_mask = Image.new("L", (w, h), 0)
    ImageDraw.Draw(tile_mask).rounded_rectangle(box, radius=radius, fill=255)

    tile = artwork_hi.copy()
    tile.putalpha(tile_mask)
    del tile_mask

    rim_w = max(1.0, 2.5 * (w / 1024.0))
    composite_rounded_outline(tile, box, radius=radius, outline=TILE_RIM_STROKE, width=rim_w)
    return tile


def build_macos_icon(output_size: int = 1024, detail: str = "full") -> Image.Image:
    """Build RGBA macOS icon following Apple's 824/1024 rounded-square grid."""
    hi_canvas = (
        output_size * SUPERSAMPLE if output_size >= 256 else SMALL_RENDER_PX
    )
    scale = hi_canvas / float(MAC_CANVAS)

    body_px = round(MAC_BODY_SIZE * scale)
    margin_px = (hi_canvas - body_px) // 2
    radius_px = MAC_CORNER_RADIUS * scale

    canvas = Image.new("RGBA", (hi_canvas, hi_canvas), (0, 0, 0, 0))

    body_box = [
        margin_px,
        margin_px,
        margin_px + body_px - 1,
        margin_px + body_px - 1,
    ]
    tile_mask = Image.new("L", (hi_canvas, hi_canvas), 0)
    ImageDraw.Draw(tile_mask).rounded_rectangle(body_box, radius=radius_px, fill=255)

    # Soft macOS drop shadow strictly inside the 100 px transparent margin
    composite_shadow(
        canvas,
        tile_mask,
        offset=(0.0, 16.0 * scale),
        blur_radius=24.0 * scale,
        color_rgb=TILE_SHADOW_RGB,
        opacity=0.22,
    )
    composite_shadow(
        canvas,
        tile_mask,
        offset=(0.0, 4.0 * scale),
        blur_radius=8.0 * scale,
        color_rgb=TILE_SHADOW_RGB,
        opacity=0.10,
    )

    # Render artwork into the 824x824 body and mask to rounded square
    artwork = render_artwork(body_px, detail=detail)
    tile_layer = Image.new("RGBA", (hi_canvas, hi_canvas), (0, 0, 0, 0))
    tile_layer.paste(artwork, (margin_px, margin_px))
    del artwork

    tile_layer.putalpha(tile_mask)
    canvas.alpha_composite(tile_layer)
    del tile_layer, tile_mask

    # Subtle outer hairline rim so the warm cream tile stays crisp on light desktops
    rim_w = max(1.0, 2.5 * scale)
    composite_rounded_outline(
        canvas,
        body_box,
        radius=radius_px,
        outline=TILE_RIM_STROKE,
        width=rim_w,
    )

    out = canvas.resize((output_size, output_size), Image.Resampling.LANCZOS)
    del canvas
    gc.collect()
    return out


# ---------------------------------------------------------------------------
# Entry Point
# ---------------------------------------------------------------------------


def main() -> None:
    APPICONSET_DIR.mkdir(parents=True, exist_ok=True)
    WINDOWS_ICO_PATH.parent.mkdir(parents=True, exist_ok=True)

    # 1. Render full artwork once at 2x supersampling (2048x2048) for iOS + Windows
    full_art_hi = render_artwork(1024 * SUPERSAMPLE, detail="full")

    # 1a. iOS 1024x1024 full-bleed opaque RGB
    ios_1024 = flatten_ios_icon(full_art_hi, 1024)
    ios_path = APPICONSET_DIR / "ios-1024.png"
    ios_1024.save(ios_path, format="PNG", optimize=True)
    del ios_1024
    print(f"Wrote {ios_path.relative_to(REPO_ROOT)}")

    # 1b. Windows large/mid frames (256, 128, 64, 48) from full rounded tile
    win_tile_hi = make_windows_rounded_tile(full_art_hi)
    del full_art_hi
    gc.collect()

    win_frames: dict[int, Image.Image] = {}
    for sz in (256, 128, 64, 48):
        win_frames[sz] = win_tile_hi.resize((sz, sz), Image.Resampling.LANCZOS)
    del win_tile_hi
    gc.collect()

    # 2. macOS 1024x1024 master + design preview
    mac_1024 = build_macos_icon(1024, detail="full")
    mac_1024_path = APPICONSET_DIR / "mac-1024.png"
    mac_1024.save(mac_1024_path, format="PNG", optimize=True)
    mac_1024.save(DESIGN_PREVIEW_PATH, format="PNG", optimize=True)
    print(f"Wrote {mac_1024_path.relative_to(REPO_ROOT)}")
    print(f"Wrote {DESIGN_PREVIEW_PATH.relative_to(REPO_ROOT)}")

    # 3. Downscaled macOS sizes (512, 256, 128, 64) from 1024 master
    for sz in (512, 256, 128, 64):
        resized = mac_1024.resize((sz, sz), Image.Resampling.LANCZOS)
        out_path = APPICONSET_DIR / f"mac-{sz}.png"
        resized.save(out_path, format="PNG", optimize=True)
        del resized
        print(f"Wrote {out_path.relative_to(REPO_ROOT)}")
    del mac_1024
    gc.collect()

    # 4. Simplified small macOS sizes (32 and 16) for crisp legibility
    for sz, mode in ((32, "medium"), (16, "small")):
        small_mac = build_macos_icon(sz, detail=mode)
        out_path = APPICONSET_DIR / f"mac-{sz}.png"
        small_mac.save(out_path, format="PNG", optimize=True)
        del small_mac
        print(f"Wrote {out_path.relative_to(REPO_ROOT)}")

    # 5. Simplified small Windows ICO frames (32, 24 -> medium; 16 -> small)
    med_tile = make_windows_rounded_tile(render_artwork(SMALL_RENDER_PX, detail="medium"))
    win_frames[32] = med_tile.resize((32, 32), Image.Resampling.LANCZOS)
    win_frames[24] = med_tile.resize((24, 24), Image.Resampling.LANCZOS)
    del med_tile

    small_tile = make_windows_rounded_tile(render_artwork(SMALL_RENDER_PX, detail="small"))
    win_frames[16] = small_tile.resize((16, 16), Image.Resampling.LANCZOS)
    del small_tile
    gc.collect()

    # Save Windows multi-size ICO (every size in WIN_ICO_SIZES supplied explicitly)
    win_frames[256].save(
        WINDOWS_ICO_PATH,
        format="ICO",
        sizes=WIN_ICO_SIZES,
        append_images=[win_frames[sz] for sz in (128, 64, 48, 32, 24, 16)],
    )
    del win_frames
    gc.collect()
    print(f"Wrote {WINDOWS_ICO_PATH.relative_to(REPO_ROOT)}")


if __name__ == "__main__":
    main()
