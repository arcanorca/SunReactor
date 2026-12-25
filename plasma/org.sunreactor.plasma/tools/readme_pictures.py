#!/usr/bin/env python3
"""Compose README and docs/THEMES.md widget screenshots (Pillow only).

Reads raw PNGs produced by tools/shot.sh (and their adjacent .log files for
exact popup coordinates from SUNREACTOR_HARNESS_POPUP), trims the harness
frame, applies uniform antialiased rounded corners, a subtle dual-mode border,
a soft drop shadow, and tight captions on a transparent ground that reads on
both GitHub light (#ffffff) and dark (#0d1117).

Take the pictures with Plasma's own font sizes, or the small text is too large:
    tools/shot.sh --font "Noto Sans:10" --small-font "Noto Sans:8" --fixed-font "Noto Sans Mono:10"
Give shots that run at the same time their own SHOT_SERVERNUM.

Usage:
    python3 tools/readme_pictures.py --raw RAW_DIR --docs docs/images
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

REPO_ROOT = Path(__file__).resolve().parents[3]
FONT_PATH = REPO_ROOT / "plasma/org.sunreactor.plasma/package/contents/fonts/IBMPlexSans-Regular.ttf"

# Balanced contrast on both #ffffff (~4.2:1) and #0d1117 (~4.4:1).
CAPTION_COLOR = (116, 125, 134, 255)
BORDER_COLOR = (128, 136, 146, 58)
SHADOW_COLOR = (0, 0, 0, 40)

LABELS = {
    "adwaita": "Adwaita",
    "arc": "Arc",
    "braun": "Braun",
    "breeze": "Breeze",
    "casiodigital": "Casio Digital",
    "commodore64": "Commodore 64",
    "cosmic": "COSMIC",
    "cyberpunk": "Cyberpunk",
    "dreamcast": "Dreamcast",
    "elementary": "elementary",
    "fluent": "Fluent",
    "hackergreen": "Hacker Green",
    "macos": "macOS",
    "material": "Material 3",
    "mint": "Mint-Y",
    "nds": "Nintendo DS",
    "nothing": "Nothing",
    "oxygen": "Oxygen",
    "ps3": "PlayStation 3",
    "sweet": "Sweet",
    "synthwave84": "Synthwave '84",
    "wii": "Nintendo Wii",
    "winxp": "Windows XP",
    "xbox360": "Xbox 360",
    "yaru": "Yaru",
}

DESKTOP_ROWS = [
    ["adwaita", "arc", "breeze", "cosmic"],
    ["elementary", "fluent", "macos", "material"],
    ["mint", "oxygen", "sweet", "yaru"],
]

# Drawn with Plasma's own controls; the others bring their own frame.
NATIVE = {tid for row in DESKTOP_ROWS for tid in row} - {"macos"}

# Grouped by height so every justified row stays balanced, flush left and right.
OWN_LAYOUT_ROWS = [
    ["commodore64", "winxp", "ps3", "dreamcast", "cyberpunk"],
    ["hackergreen", "synthwave84", "xbox360", "wii"],
    ["casiodigital", "nds", "braun", "nothing"],
]

# Eight themes chosen for visual and layout contrast (2 balanced rows of 4).
WALL_ROWS = [
    [("light_breeze_popup_2.0.png", "Breeze"), ("desk_macos_popup_2.0.png", "macOS"),
     ("own_ps3_popup_2.0.png", "PlayStation 3"), ("own_dreamcast_popup_2.0.png", "Dreamcast")],
    [("own_cyberpunk_popup_2.0.png", "Cyberpunk"), ("own_braun_popup_2.0.png", "Braun"),
     ("own_wii_popup_2.0.png", "Nintendo Wii"), ("own_nothing_popup_2.0.png", "Nothing")],
]


def load_font(size: int) -> ImageFont.FreeTypeFont:
    if FONT_PATH.is_file():
        return ImageFont.truetype(str(FONT_PATH), size)
    return ImageFont.load_default(size)


def plasma_margin(im: Image.Image, margin: int = 16) -> Image.Image:
    """Swap the harness hairline for the margin Plasma's popup has around a native theme."""
    ground = im.getpixel((6, im.height // 2))
    corner = 10
    inner = im.crop((3, 3, im.width - 3, im.height - 3))
    w, h = inner.size
    for x, y in ((0, 0), (w - corner, 0), (0, h - corner), (w - corner, h - corner)):
        inner.paste(ground, (x, y, x + corner, y + corner))
    out = Image.new("RGBA", (w + 2 * margin, h + 2 * margin), ground)
    out.paste(inner, (margin, margin))
    return out


def crop_popup(png_path: Path) -> Image.Image:
    im = cut_popup(png_path)
    theme = png_path.name.split("_")[1]
    return plasma_margin(im) if theme in NATIVE else im


def cut_popup(png_path: Path) -> Image.Image:
    im = Image.open(png_path).convert("RGBA")
    log_path = png_path.with_suffix(".log")
    if log_path.is_file():
        popup = None
        for line in log_path.read_text(errors="replace").splitlines():
            if "SUNREACTOR_HARNESS_POPUP " in line:
                popup = json.loads(line.split("SUNREACTOR_HARNESS_POPUP ", 1)[1])
        if popup is not None:
            dpr = float(popup["dpr"])
            left = round(popup["x"] * dpr)
            top = round(popup["y"] * dpr)
            right = round((popup["x"] + popup["width"]) * dpr)
            bottom = round((popup["y"] + popup["height"]) * dpr)
            if 0 <= left < right <= im.width and 0 <= top < bottom <= im.height:
                return im.crop((left, top, right, bottom))
    return im


def round_tile(im: Image.Image, radius: int, border_px: int = 2) -> Image.Image:
    """Clip im to a supersampled rounded rectangle with a subtle dual-mode border."""
    w, h = im.size
    ss = 4
    mask_hi = Image.new("L", (w * ss, h * ss), 0)
    ImageDraw.Draw(mask_hi).rounded_rectangle(
        (0, 0, w * ss - 1, h * ss - 1), radius=radius * ss, fill=255
    )
    mask = mask_hi.resize((w, h), Image.Resampling.LANCZOS)

    out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    out.paste(im.convert("RGBA"), (0, 0), mask)

    border_hi = Image.new("RGBA", (w * ss, h * ss), (0, 0, 0, 0))
    half = (border_px * ss) // 2
    ImageDraw.Draw(border_hi).rounded_rectangle(
        (half, half, w * ss - 1 - half, h * ss - 1 - half),
        radius=max(0, radius * ss - half),
        outline=BORDER_COLOR,
        width=border_px * ss,
    )
    border = border_hi.resize((w, h), Image.Resampling.LANCZOS)
    return Image.alpha_composite(out, border)


def draw_shadow(canvas: Image.Image, box: tuple[int, int, int, int], radius: int, blur: int, dy: int) -> None:
    x, y, w, h = box
    pad = blur * 2 + abs(dy) + 4
    sw, sh = w + pad * 2, h + pad * 2
    sh_img = Image.new("RGBA", (sw, sh), (0, 0, 0, 0))
    ImageDraw.Draw(sh_img).rounded_rectangle(
        (pad, pad + dy, pad + w - 1, pad + dy + h - 1),
        radius=radius,
        fill=SHADOW_COLOR,
    )
    sh_img = sh_img.filter(ImageFilter.GaussianBlur(blur))
    canvas.alpha_composite(sh_img, (x - pad, y - pad))


def compose_rows(
    rows: list[list[tuple[Image.Image, str]]],
    width: int,
    *,
    pad_x: int = 24,
    pad_top: int = 20,
    pad_bottom: int = 22,
    gap_x: int = 26,
    gap_y: int = 28,
    radius: int = 14,
    shadow_blur: int = 10,
    shadow_dy: int = 5,
    font_size: int = 24,
    caption_gap: int = 11,
    show_captions: bool = True,
    border_px: int = 2,
) -> Image.Image:
    inner_w = width - pad_x * 2
    font = load_font(font_size)
    measure = ImageDraw.Draw(Image.new("RGBA", (1, 1)))
    cap_h = 0
    if show_captions:
        ascent, descent = font.getmetrics()
        cap_h = ascent + descent

    laid_out = []
    total_h = pad_top
    for r_idx, row in enumerate(rows):
        avail = inner_w - gap_x * (len(row) - 1)
        aspect_sum = sum(im.width / im.height for im, _ in row)
        row_h = max(1, round(avail / aspect_sum))
        widths = [max(1, round(row_h * im.width / im.height)) for im, _ in row]
        diff = avail - sum(widths)
        if diff:
            widest = max(range(len(widths)), key=lambda i: widths[i])
            widths[widest] += diff

        items = []
        x = pad_x
        for (im, label), tw in zip(row, widths):
            items.append((im, label, x, total_h, tw, row_h))
            x += tw + gap_x
        laid_out.append(items)
        total_h += row_h + (caption_gap + cap_h if show_captions else 0)
        if r_idx < len(rows) - 1:
            total_h += gap_y
    total_h += pad_bottom

    canvas = Image.new("RGBA", (width, total_h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(canvas)
    for items in laid_out:
        for im, label, x, y, tw, th in items:
            resized = im.resize((tw, th), Image.Resampling.LANCZOS)
            tile_radius = max(8, min(radius, round(min(tw, th) * 0.036)))
            draw_shadow(canvas, (x, y, tw, th), tile_radius, shadow_blur, shadow_dy)
            tile = round_tile(resized, tile_radius, border_px=border_px)
            canvas.alpha_composite(tile, (x, y))
            if show_captions and label:
                tb = measure.textbbox((0, 0), label, font=font)
                tx = x + (tw - (tb[2] - tb[0])) // 2 - tb[0]
                ty = y + th + caption_gap
                draw.text((tx, ty), label, font=font, fill=CAPTION_COLOR)
    return canvas


def save_png(im: Image.Image, path: Path, max_bytes: int = 900 * 1024) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    im.save(path, format="PNG", optimize=True, compress_level=9)
    size = path.stat().st_size
    flag = "  [OVER 900KB]" if size > max_bytes else ""
    print(f"{path}: {im.width}x{im.height}, {size / 1024:.1f} KB{flag}")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--raw", type=Path, required=True, help="Directory with shot.sh outputs")
    ap.add_argument("--docs", type=Path, default=REPO_ROOT / "docs/images")
    args = ap.parse_args()
    raw: Path = args.raw
    docs: Path = args.docs

    # Standalone Breeze widgets (linked from docs/PLASMA.md).
    for scheme, fname in [("light", "light_breeze_popup_2.0.png"), ("dark", "desk_breeze_popup_2.0.png")]:
        im = crop_popup(raw / fname)
        out = compose_rows([[(im, "")]], width=im.width + 44, pad_x=22, pad_top=18, pad_bottom=24,
                           radius=16, shadow_blur=10, shadow_dy=5, show_captions=False)
        save_png(out, docs / f"widget-breeze-{scheme}.png")

    # Hero pair: Breeze widget (light / dark) + terminal UI at equal height.
    tui = Image.open(docs / "tui-breeze.png").convert("RGBA")
    for scheme, fname in [("light", "light_breeze_popup_2.0.png"), ("dark", "desk_breeze_popup_2.0.png")]:
        widget = crop_popup(raw / fname)
        out = compose_rows(
            [[(widget, "Plasma widget"), (tui, "Terminal UI")]],
            width=1660, pad_x=24, pad_top=18, pad_bottom=18,
            gap_x=32, radius=14, shadow_blur=10, shadow_dy=5,
            font_size=24, caption_gap=12,
        )
        save_png(out, docs / f"hero-{scheme}.png")

    # README theme wall: 8 distinct themes in 2 balanced rows of 4.
    wall = [[(crop_popup(raw / fname), label) for fname, label in row] for row in WALL_ROWS]
    save_png(
        compose_rows(wall, width=1600, pad_x=22, pad_top=18, pad_bottom=18,
                     gap_x=24, gap_y=26, radius=13, shadow_blur=9, shadow_dy=4,
                     font_size=22, caption_gap=10),
        docs / "themes-wall.png",
    )

    # docs/THEMES.md: complete Desktop group (12 themes).
    desktop = [[(crop_popup(raw / f"desk_{tid}_popup_2.0.png"), LABELS[tid]) for tid in row]
               for row in DESKTOP_ROWS]
    save_png(
        compose_rows(desktop, width=1500, pad_x=20, pad_top=16, pad_bottom=16,
                     gap_x=22, gap_y=24, radius=12, shadow_blur=8, shadow_dy=4,
                     font_size=22, caption_gap=9),
        docs / "themes-desktop.png",
    )

    # docs/THEMES.md: complete own-layout group incl. Dreamcast (13 themes).
    own = [[(crop_popup(raw / f"own_{tid}_popup_2.0.png"), LABELS[tid]) for tid in row]
           for row in OWN_LAYOUT_ROWS]
    save_png(
        compose_rows(own, width=1160, pad_x=18, pad_top=16, pad_bottom=16,
                     gap_x=18, gap_y=20, radius=10, shadow_blur=7, shadow_dy=3,
                     font_size=19, caption_gap=8),
        docs / "themes-own-layout.png",
    )

    # docs/THEMES.md: Dreamcast both pages.
    dc_b = crop_popup(raw / "own_dreamcast_popup_2.0.png")
    dc_w = crop_popup(raw / "wx_dreamcast_popup_2.0.png")
    save_png(
        compose_rows([[(dc_b, "Brightness"), (dc_w, "Weather")]],
                     width=1360, pad_x=22, pad_top=18, pad_bottom=18,
                     gap_x=32, radius=14, shadow_blur=9, shadow_dy=5,
                     font_size=24, caption_gap=11),
        docs / "theme-dreamcast.png",
    )


if __name__ == "__main__":
    main()
