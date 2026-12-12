#!/usr/bin/env python3
"""
App icon generator for 「筆記」 (Markdown note-taking app for macOS & iOS).

Design (Material Design 3, Light):
  - Light cool-tinted M3 surface tile (#F7F9FE -> #E4ECFA) with soft downward
    elevation shadows (tinted deep indigo #1A237E at low opacity).
  - Elevated geometric notebook silhouette on pure white (#FFFFFF) with a
    saturated Material Indigo spine (#3949AB, binding crease #283593) on the
    left and a Material Deep Orange bookmark ribbon (#F4511E) with a clean
    V-notch and soft elevation shadow at the top-right.
  - Bold geometric Markdown "#" mark (#3949AB, 9 deg slant, rounded caps)
    paired with two clean rounded text bars (#9FA8DA, #C5CAE9).
  - Dedicated simplified variants for 32x32 and 16x16 so the notebook spine,
    bookmark, and "#" mark stay crisp and legible at small sizes.

Outputs (relative to repo root):
  - resources/app-icon-design.png                               (1024x1024 RGBA)
  - resources/AppIcons.xcassets/AppIcon.appiconset/ios-1024.png (1024x1024 RGB, opaque, full-bleed)
  - resources/AppIcons.xcassets/AppIcon.appiconset/mac-{16,32,64,128,256,512,1024}.png (RGBA)

How to regenerate (from repo root):
  python3 resources/icon/make_icon.py

Requirements: Python 3 + Pillow (PIL). No external fonts or extra packages.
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

# ---------------------------------------------------------------------------
# Material Design 3 Light Palette
# ---------------------------------------------------------------------------

TILE_BG_TOP = (247, 249, 254)       # #F7F9FE — M3 light surface (cool tint)
TILE_BG_BOTTOM = (228, 236, 250)    # #E4ECFA — subtle tonal shift downward
TILE_RIM_STROKE = (26, 35, 126, 26) # subtle edge definition on light wallpapers

PAGE_WHITE = (255, 255, 255, 255)   # #FFFFFF — elevated note sheet
PAGE_STROKE = (40, 53, 147, 24)     # crisp subtle outline on light tile

INDIGO_PRIMARY = (57, 73, 171, 255) # #3949AB — Material Indigo 600 (spine & #)
INDIGO_CREASE = (40, 53, 147, 255)  # #283593 — Material Indigo 800 (hinge)
INDIGO_LINE_1 = (159, 168, 218, 255)# #9FA8DA — Material Indigo 200 (text line 1)
INDIGO_LINE_2 = (197, 202, 233, 255)# #C5CAE9 — Material Indigo 100 (text line 2)

CORAL_ACCENT = (244, 81, 30, 255)   # #F4511E — Material Deep Orange 600 (bookmark)
CORAL_SHADOW_RGB = (26, 35, 126)    # #1A237E — M3 indigo-tinted shadow
TILE_SHADOW_RGB = (15, 23, 42)      # #0F172A — neutral cool slate outer shadow

# macOS icon grid (on 1024x1024 master canvas)
MAC_CANVAS = 1024
MAC_BODY_SIZE = 824
MAC_MARGIN = (MAC_CANVAS - MAC_BODY_SIZE) // 2  # 100 px
MAC_CORNER_RADIUS = 185

SUPERSAMPLE = 4


# ---------------------------------------------------------------------------
# Drawing Primitives
# ---------------------------------------------------------------------------


def make_vertical_gradient(
    width: int,
    height: int,
    top_rgb: tuple[int, int, int],
    bottom_rgb: tuple[int, int, int],
) -> Image.Image:
    """Create a smooth vertical RGBA gradient using a 1xH strip stretched to WxH."""
    strip = Image.new("RGBA", (1, height))
    pixels = strip.load()
    denom = max(height - 1, 1)
    for y in range(height):
        t = y / denom
        r = round(top_rgb[0] + (bottom_rgb[0] - top_rgb[0]) * t)
        g = round(top_rgb[1] + (bottom_rgb[1] - top_rgb[1]) * t)
        b = round(top_rgb[2] + (bottom_rgb[2] - top_rgb[2]) * t)
        pixels[0, y] = (r, g, b, 255)
    return strip.resize((width, height), Image.Resampling.NEAREST)


def composite_shadow(
    canvas: Image.Image,
    shape_mask: Image.Image,
    offset: tuple[float, float],
    blur_radius: float,
    color_rgb: tuple[int, int, int],
    opacity: float,
    clip_mask: Image.Image | None = None,
) -> None:
    """Composite a soft Material elevation shadow onto canvas in-place.

    Blurs at half resolution (single-channel L) to stay fast and memory-light
    while remaining visually identical at 4x supersampling.
    """
    w, h = canvas.size
    scale = 2 if w >= 2048 else 1
    sw, sh = w // scale, h // scale

    small = shape_mask.resize((sw, sh), Image.Resampling.BILINEAR) if scale > 1 else shape_mask.copy()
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

    alpha = alpha.point(lambda p: round(p * opacity))
    if clip_mask is not None:
        alpha = ImageChops.multiply(alpha, clip_mask)

    shadow_layer = Image.new("RGBA", (w, h), (*color_rgb, 255))
    shadow_layer.putalpha(alpha)
    del alpha

    canvas.alpha_composite(shadow_layer)
    del shadow_layer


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

    alpha = ring.point(lambda p: round(p * outline[3] / 255.0))
    del ring
    overlay = Image.new("RGBA", canvas.size, (*outline[:3], 255))
    overlay.putalpha(alpha)
    del alpha
    canvas.alpha_composite(overlay)
    del overlay


def draw_capsule(
    draw: ImageDraw.ImageDraw,
    p1: tuple[float, float],
    p2: tuple[float, float],
    thickness: float,
    fill: tuple[int, int, int, int],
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


def draw_hash_mark(
    draw: ImageDraw.ImageDraw,
    cx: float,
    cy: float,
    height: float,
    thickness: float,
    fill: tuple[int, int, int, int],
    slant_ratio: float = 0.155,
    v_sep_ratio: float = 0.215,
    h_sep_ratio: float = 0.180,
) -> None:
    """Draw a crisp geometric Markdown '#' symbol with symmetric overhangs."""
    half_h = height / 2.0
    width = height * 0.96
    half_w = width / 2.0

    # Vertical strokes (slanted rightward at top)
    v_dx = half_h * slant_ratio
    v_sep = width * v_sep_ratio  # distance of each vertical from center
    for sign in (-1.0, 1.0):
        vx = cx + sign * v_sep
        p_top = (vx + v_dx, cy - half_h + thickness / 2.0)
        p_bot = (vx - v_dx, cy + half_h - thickness / 2.0)
        draw_capsule(draw, p_top, p_bot, thickness, fill)

    # Horizontal strokes (shifted proportionally to slant so overhangs match)
    h_sep = height * h_sep_ratio
    for sign in (-1.0, 1.0):
        hy = cy + sign * h_sep
        # At y = cy + sign * h_sep, verticals shift by -(sign * h_sep) * slant_ratio
        shift_x = -(sign * h_sep) * slant_ratio
        p_left = (cx + shift_x - half_w + thickness / 2.0, hy)
        p_right = (cx + shift_x + half_w - thickness / 2.0, hy)
        draw_capsule(draw, p_left, p_right, thickness, fill)


# ---------------------------------------------------------------------------
# Artwork Renderer (in normalized 0..1024 coordinates, scaled to WxH)
# ---------------------------------------------------------------------------


def render_artwork(size: int, detail: str = "full") -> Image.Image:
    """Render the full-bleed square icon artwork at `size x size`.

    detail:
      - "full":   1024 master (spine, crease, bookmark, bold #, 2 text bars)
      - "medium": 32 px variant (enlarged #, 1 bold text bar, wider spine/bookmark)
      - "small":  16 px variant (bold notebook spine, bookmark, hero # only)
    """
    s = size / 1024.0

    def sc(v: float) -> float:
        return v * s

    canvas = make_vertical_gradient(size, size, TILE_BG_TOP, TILE_BG_BOTTOM)

    # --- Notebook body geometry ---
    if detail == "full":
        nb_left, nb_top, nb_right, nb_bottom = 136, 120, 888, 904
        nb_radius = 84
        spine_w = 152
        crease_w = 20
    elif detail == "medium":
        nb_left, nb_top, nb_right, nb_bottom = 104, 96, 920, 928
        nb_radius = 92
        spine_w = 176
        crease_w = 0
    else:  # small (16x16)
        nb_left, nb_top, nb_right, nb_bottom = 76, 72, 948, 952
        nb_radius = 104
        spine_w = 208
        crease_w = 0

    nb_box = [sc(nb_left), sc(nb_top), sc(nb_right), sc(nb_bottom)]
    nb_rad_px = sc(nb_radius)

    # Mask of the unified notebook silhouette
    nb_mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(nb_mask).rounded_rectangle(nb_box, radius=nb_rad_px, fill=255)

    # --- M3 Elevation Shadows under Notebook ---
    composite_shadow(
        canvas,
        nb_mask,
        offset=(0, sc(24)),
        blur_radius=sc(30),
        color_rgb=CORAL_SHADOW_RGB,
        opacity=0.17,
    )
    composite_shadow(
        canvas,
        nb_mask,
        offset=(0, sc(6)),
        blur_radius=sc(10),
        color_rgb=CORAL_SHADOW_RGB,
        opacity=0.09,
    )

    # --- Notebook interior layer (clipped cleanly to nb_mask) ---
    nb_layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    nb_draw = ImageDraw.Draw(nb_layer)

    # White note sheet base
    nb_draw.rounded_rectangle(nb_box, radius=nb_rad_px, fill=PAGE_WHITE)

    # Indigo spine on left edge
    spine_right = nb_left + spine_w
    nb_draw.rectangle(
        [sc(nb_left), sc(nb_top), sc(spine_right), sc(nb_bottom)],
        fill=INDIGO_PRIMARY,
    )
    if crease_w > 0:
        nb_draw.rectangle(
            [sc(spine_right - crease_w), sc(nb_top), sc(spine_right), sc(nb_bottom)],
            fill=INDIGO_CREASE,
        )

    # --- Bookmark ribbon (top-right of white page) ---
    if detail == "full":
        bm_left, bm_right = 696, 808
        bm_top, bm_bottom = nb_top, nb_top + 208
        bm_notch = 44
        bm_shadow_dy, bm_shadow_blur = 10, 14
    elif detail == "medium":
        bm_left, bm_right = 696, 824
        bm_top, bm_bottom = nb_top, nb_top + 220
        bm_notch = 46
        bm_shadow_dy, bm_shadow_blur = 10, 14
    else:
        bm_left, bm_right = 716, 860
        bm_top, bm_bottom = nb_top, nb_top + 224
        bm_notch = 48
        bm_shadow_dy, bm_shadow_blur = 8, 12

    bm_mid_x = (bm_left + bm_right) / 2.0
    bm_poly = [
        (sc(bm_left), sc(bm_top)),
        (sc(bm_right), sc(bm_top)),
        (sc(bm_right), sc(bm_bottom)),
        (sc(bm_mid_x), sc(bm_bottom - bm_notch)),
        (sc(bm_left), sc(bm_bottom)),
    ]

    bm_mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(bm_mask).polygon(bm_poly, fill=255)
    composite_shadow(
        nb_layer,
        bm_mask,
        offset=(0, sc(bm_shadow_dy)),
        blur_radius=sc(bm_shadow_blur),
        color_rgb=CORAL_SHADOW_RGB,
        opacity=0.18,
        clip_mask=nb_mask,
    )
    del bm_mask

    nb_draw = ImageDraw.Draw(nb_layer)
    nb_draw.polygon(bm_poly, fill=CORAL_ACCENT)

    # --- Markdown '#' mark and text lines ---
    page_left = spine_right
    page_right = nb_right
    page_cx = (page_left + page_right) / 2.0

    if detail == "full":
        # Bold '#' aligned to 80 px left margin (x=368), balanced with bookmark (x=696..808)
        draw_hash_mark(
            nb_draw,
            cx=sc(496),
            cy=sc(392),
            height=sc(268),
            thickness=sc(46),
            fill=INDIGO_PRIMARY,
            slant_ratio=0.15,
            v_sep_ratio=0.22,
            h_sep_ratio=0.185,
        )
        # Two clean geometric text lines (80 px left/right page margins, 138 px top/bottom symmetry)
        line_left = 368
        line_h = 52
        line_r = line_h / 2.0
        nb_draw.rounded_rectangle(
            [sc(line_left), sc(616), sc(808), sc(616 + line_h)],
            radius=sc(line_r),
            fill=INDIGO_LINE_1,
        )
        nb_draw.rounded_rectangle(
            [sc(line_left), sc(714), sc(668), sc(714 + line_h)],
            radius=sc(line_r),
            fill=INDIGO_LINE_2,
        )
    elif detail == "medium":
        # 32x32: bigger, open '#' and one clear thick text bar
        draw_hash_mark(
            nb_draw,
            cx=sc(504),
            cy=sc(416),
            height=sc(324),
            thickness=sc(56),
            fill=INDIGO_PRIMARY,
            slant_ratio=0.12,
            v_sep_ratio=0.228,
            h_sep_ratio=0.19,
        )
        line_left = 356
        line_h = 68
        nb_draw.rounded_rectangle(
            [sc(line_left), sc(692), sc(824), sc(692 + line_h)],
            radius=sc(line_h / 2.0),
            fill=INDIGO_LINE_1,
        )
    else:
        # 16x16: hero '#' with open center counter and clean separation from bookmark
        draw_hash_mark(
            nb_draw,
            cx=sc(page_cx - 28),
            cy=sc(594),
            height=sc(436),
            thickness=sc(72),
            fill=INDIGO_PRIMARY,
            slant_ratio=0.07,
            v_sep_ratio=0.238,
            h_sep_ratio=0.20,
        )

    # Clip nb_layer cleanly to the rounded notebook silhouette
    nb_alpha = nb_layer.getchannel("A")
    nb_layer.putalpha(ImageChops.multiply(nb_alpha, nb_mask))
    del nb_alpha

    canvas.alpha_composite(nb_layer)
    del nb_layer

    # Crisp subtle hairline around the notebook (uniform inner mask stroke)
    if detail == "full":
        composite_rounded_outline(
            canvas,
            nb_box,
            radius=nb_rad_px,
            outline=PAGE_STROKE,
            width=max(1.0, sc(2.5)),
        )

    del nb_mask
    return canvas


# ---------------------------------------------------------------------------
# Platform Icon Builders
# ---------------------------------------------------------------------------


def build_ios_icon(output_size: int = 1024) -> Image.Image:
    """Build 1024x1024 full-bleed opaque RGB icon for iOS (no alpha channel)."""
    hi_size = output_size * SUPERSAMPLE
    hi = render_artwork(hi_size, detail="full")
    down = hi.resize((output_size, output_size), Image.Resampling.LANCZOS)
    del hi
    # Flatten onto opaque background to guarantee RGB with no alpha
    rgb = Image.new("RGB", (output_size, output_size), TILE_BG_TOP)
    rgb.paste(down, (0, 0), down)
    del down
    gc.collect()
    return rgb


def build_macos_icon(output_size: int = 1024, detail: str = "full") -> Image.Image:
    """Build RGBA macOS icon following Apple's 824/1024 rounded-square grid."""
    hi_canvas = output_size * SUPERSAMPLE
    scale = hi_canvas / float(MAC_CANVAS)

    body_px = round(MAC_BODY_SIZE * scale)
    margin_px = (hi_canvas - body_px) // 2
    radius_px = MAC_CORNER_RADIUS * scale

    canvas = Image.new("RGBA", (hi_canvas, hi_canvas), (0, 0, 0, 0))

    # Rounded-square tile mask (inclusive coords match pasted artwork bounds)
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
        offset=(0, 16 * scale),
        blur_radius=24 * scale,
        color_rgb=TILE_SHADOW_RGB,
        opacity=0.22,
    )
    composite_shadow(
        canvas,
        tile_mask,
        offset=(0, 4 * scale),
        blur_radius=8 * scale,
        color_rgb=TILE_SHADOW_RGB,
        opacity=0.11,
    )

    # Render artwork into the 824x824 body and mask to rounded square
    artwork = render_artwork(body_px, detail=detail)
    tile_layer = Image.new("RGBA", (hi_canvas, hi_canvas), (0, 0, 0, 0))
    tile_layer.paste(artwork, (margin_px, margin_px))
    del artwork

    tile_layer.putalpha(tile_mask)
    canvas.alpha_composite(tile_layer)
    del tile_layer, tile_mask

    # Subtle outer hairline rim (uniform inner mask stroke)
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

    # 1. iOS 1024x1024 full-bleed opaque RGB
    ios_1024 = build_ios_icon(1024)
    ios_path = APPICONSET_DIR / "ios-1024.png"
    ios_1024.save(ios_path, format="PNG", optimize=True)
    del ios_1024
    gc.collect()
    print(f"Wrote {ios_path.relative_to(REPO_ROOT)}")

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
        print(f"Wrote {out_path.relative_to(REPO_ROOT)}")
    del mac_1024
    gc.collect()

    # 4. Simplified small macOS sizes (32 and 16) for maximum legibility
    for sz, mode in ((32, "medium"), (16, "small")):
        small_icon = build_macos_icon(sz, detail=mode)
        out_path = APPICONSET_DIR / f"mac-{sz}.png"
        small_icon.save(out_path, format="PNG", optimize=True)
        print(f"Wrote {out_path.relative_to(REPO_ROOT)}")


if __name__ == "__main__":
    main()
