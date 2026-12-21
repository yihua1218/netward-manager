#!/usr/bin/env python3
"""Generate Netward Manager cross-platform icon assets from a master artwork image.

Usage:
    python3 scripts/generate-icons.py <source_image> [--preview-dir <dir>]

Requires Pillow (PIL). On macOS, uses system `iconutil` to build `desktop/assets/icon.icns`.
"""

from __future__ import annotations

import argparse
import json
import math
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageEnhance, ImageFilter

REPO_ROOT = Path(__file__).resolve().parent.parent
DESKTOP_ASSETS = REPO_ROOT / "desktop" / "assets"
FRONTEND_PUBLIC = REPO_ROOT / "frontend" / "public"

# Master artwork geometry (1024x1024 source with centered rounded-square subject)
DEFAULT_CROP_FRAC = (165 / 1024, 165 / 1024, 859 / 1024, 859 / 1024)
CORNER_RATIO = 0.438  # corner radius / half-size (~21.9% of side, Apple squircle profile)
EDGE_INSET_FRAC = 1.6 / 694  # trim dark JPEG halo while preserving the glass bevel


def rounded_rect_mask(size: int, corner_ratio: float = CORNER_RATIO, inset_px: float = 0.0) -> Image.Image:
    """Create an anti-aliased L-mode mask using an exact signed distance field."""
    cx = (size - 1) / 2.0
    cy = (size - 1) / 2.0
    half = size / 2.0 - inset_px
    radius = half * corner_ratio
    inner = half - radius
    aa = 0.85

    mask = Image.new("L", (size, size), 0)
    buf = bytearray(size * size)
    idx = 0
    for y in range(size):
        dy = abs(y - cy) - inner
        dy_pos = dy if dy > 0.0 else 0.0
        for x in range(size):
            dx = abs(x - cx) - inner
            if dx > 0.0 and dy > 0.0:
                dist = math.hypot(dx, dy_pos) - radius
            else:
                dist = (dx if dx > dy else dy) - radius
            if dist <= -aa:
                val = 255
            elif dist >= aa:
                val = 0
            else:
                t = (aa - dist) / (2.0 * aa)
                # smoothstep for clean anti-aliasing
                t = t * t * (3.0 - 2.0 * t)
                val = int(round(t * 255))
            buf[idx] = val
            idx += 1
    mask.frombytes(bytes(buf))
    return mask


def extract_subject(source: Image.Image) -> Image.Image:
    """Crop the central squircle subject and apply a clean anti-aliased alpha mask."""
    rgb = source.convert("RGB")
    w, h = rgb.size
    box = (
        int(round(DEFAULT_CROP_FRAC[0] * w)),
        int(round(DEFAULT_CROP_FRAC[1] * h)),
        int(round(DEFAULT_CROP_FRAC[2] * w)),
        int(round(DEFAULT_CROP_FRAC[3] * h)),
    )
    cropped = rgb.crop(box)
    # Normalize to exact square
    side = min(cropped.size)
    if cropped.size != (side, side):
        cropped = cropped.resize((side, side), Image.Resampling.LANCZOS)

    inset_px = EDGE_INSET_FRAC * side
    mask = rounded_rect_mask(side, corner_ratio=CORNER_RATIO, inset_px=inset_px)
    rgba = cropped.convert("RGBA")
    rgba.putalpha(mask)
    return rgba


def resize_clean(img: Image.Image, size: int, sharpen_small: bool = False) -> Image.Image:
    """Premultiplied-alpha aware resize to prevent dark edge fringes."""
    # Resize RGB and A with premultiplied RGB to avoid dark-color bleeding at transparent edges
    r, g, b, a = img.split()
    src_rgba = img.convert("RGBA")
    sw, sh = src_rgba.size
    px = src_rgba.tobytes()
    premul = bytearray(len(px))
    for i in range(0, len(px), 4):
        alpha = px[i + 3]
        if alpha == 255:
            premul[i] = px[i]
            premul[i + 1] = px[i + 1]
            premul[i + 2] = px[i + 2]
            premul[i + 3] = 255
        elif alpha == 0:
            premul[i] = premul[i + 1] = premul[i + 2] = premul[i + 3] = 0
        else:
            premul[i] = (px[i] * alpha + 127) // 255
            premul[i + 1] = (px[i + 1] * alpha + 127) // 255
            premul[i + 2] = (px[i + 2] * alpha + 127) // 255
            premul[i + 3] = alpha

    pm_img = Image.frombytes("RGBA", (sw, sh), bytes(premul))
    resized_pm = pm_img.resize((size, size), Image.Resampling.LANCZOS)

    rpx = resized_pm.tobytes()
    out = bytearray(len(rpx))
    for i in range(0, len(rpx), 4):
        alpha = rpx[i + 3]
        if alpha == 0:
            out[i] = out[i + 1] = out[i + 2] = out[i + 3] = 0
        elif alpha == 255:
            out[i] = rpx[i]
            out[i + 1] = rpx[i + 1]
            out[i + 2] = rpx[i + 2]
            out[i + 3] = 255
        else:
            out[i] = min(255, (rpx[i] * 255 + alpha // 2) // alpha)
            out[i + 1] = min(255, (rpx[i + 1] * 255 + alpha // 2) // alpha)
            out[i + 2] = min(255, (rpx[i + 2] * 255 + alpha // 2) // alpha)
            out[i + 3] = alpha

    result = Image.frombytes("RGBA", (size, size), bytes(out))
    if sharpen_small and size <= 32:
        # Subtle unsharp on RGB only so 16px/32px keyhole & shield stay legible
        rr, gg, bb, aa = result.split()
        rgb_sharp = ImageEnhance.Sharpness(Image.merge("RGB", (rr, gg, bb))).enhance(1.22)
        sr, sg, sb = rgb_sharp.split()
        result = Image.merge("RGBA", (sr, sg, sb, aa))
    return result


def make_padded_icon(subject: Image.Image, canvas_size: int, padding_frac: float, shadow: bool = False) -> Image.Image:
    """Center the subject on a transparent canvas with optional subtle macOS-style drop shadow."""
    inner = int(round(canvas_size * (1.0 - 2.0 * padding_frac)))
    scaled = resize_clean(subject, inner)
    offset = (canvas_size - inner) // 2
    canvas = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))

    if shadow:
        # Subtle soft bottom shadow consistent with macOS HIG icon template
        alpha = scaled.getchannel("A")
        shadow_layer = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
        shadow_mask = Image.new("L", (canvas_size, canvas_size), 0)
        dy = max(1, int(round(canvas_size * 0.012)))
        shadow_mask.paste(alpha, (offset, offset + dy))
        blur_r = canvas_size * 0.018
        shadow_mask = shadow_mask.filter(ImageFilter.GaussianBlur(radius=blur_r))
        # Scale shadow opacity to ~26%
        shadow_mask = shadow_mask.point(lambda v: int(round(v * 0.26)))
        shadow_layer.paste((0, 0, 0, 255), (0, 0), shadow_mask)
        canvas = Image.alpha_composite(canvas, shadow_layer)

    fg = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
    fg.paste(scaled, (offset, offset))
    return Image.alpha_composite(canvas, fg)


def make_apple_touch_icon(source: Image.Image, size: int = 180) -> Image.Image:
    """Create a full-bleed opaque 180x180 icon for iOS/Safari (no transparent corners)."""
    subject = extract_subject(source)
    # Sample interior colors near the 4 corners (just inside the glass bevel) for a seamless gradient fill
    s = subject.size[0]
    m = int(round(s * 0.16))
    tl = subject.getpixel((m, m))[:3]
    tr = subject.getpixel((s - 1 - m, m))[:3]
    bl = subject.getpixel((m, s - 1 - m))[:3]
    br = subject.getpixel((s - 1 - m, s - 1 - m))[:3]

    bg = Image.new("RGB", (size, size))
    buf = bytearray(size * size * 3)
    idx = 0
    denom = max(1, size - 1)
    for y in range(size):
        ty = y / denom
        for x in range(size):
            tx = x / denom
            for c in range(3):
                top = tl[c] * (1.0 - tx) + tr[c] * tx
                bot = bl[c] * (1.0 - tx) + br[c] * tx
                buf[idx] = int(round(top * (1.0 - ty) + bot * ty))
                idx += 1
    bg.frombytes(bytes(buf))

    # Slightly zoom subject (103%) so its glass border integrates cleanly inside iOS's squircle clip
    zoomed_size = int(round(size * 1.02))
    fg = resize_clean(subject, zoomed_size)
    offset = (size - zoomed_size) // 2
    out = bg.convert("RGBA")
    layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    layer.paste(fg, (offset, offset))
    out = Image.alpha_composite(out, layer).convert("RGB")
    return out


def save_ico(subject: Image.Image, dest: Path, sizes: list[int], padding_frac: float = 0.0) -> None:
    """Save a multi-size standard Windows/Web .ico file with individually resampled frames."""
    frames: list[Image.Image] = []
    for sz in sizes:
        if padding_frac > 0.0 and sz >= 48:
            frame = make_padded_icon(subject, sz, padding_frac=padding_frac, shadow=False)
        else:
            frame = resize_clean(subject, sz, sharpen_small=(sz <= 32))
        frames.append(frame)

    # Pillow saves all images when the largest is base and append_images has the rest
    frames_desc = sorted(frames, key=lambda im: im.size[0], reverse=True)
    frames_desc[0].save(
        dest,
        format="ICO",
        sizes=[im.size for im in frames_desc],
        append_images=frames_desc[1:],
    )


def build_macos_icns(macos_master: Image.Image, dest: Path) -> None:
    """Build desktop/assets/icon.icns using macOS iconutil and remove temporary iconset."""
    iconutil = shutil.which("iconutil")
    if not iconutil:
        raise RuntimeError("iconutil not found; macOS is required to generate .icns")

    iconset_specs = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ]

    with tempfile.TemporaryDirectory(prefix="netward-iconset-") as tmpdir:
        iconset_dir = Path(tmpdir) / "icon.iconset"
        iconset_dir.mkdir()
        for filename, sz in iconset_specs:
            resized = macos_master if sz == 1024 else resize_clean(macos_master, sz, sharpen_small=(sz <= 32))
            resized.save(iconset_dir / filename, format="PNG", optimize=True)
        subprocess.run(
            [iconutil, "-c", "icns", str(iconset_dir), "-o", str(dest)],
            check=True,
        )


def write_webmanifest(dest: Path) -> None:
    manifest = {
        "name": "Netward Manager",
        "short_name": "Netward",
        "icons": [
            {
                "src": "/icon-192.png",
                "sizes": "192x192",
                "type": "image/png",
            },
            {
                "src": "/icon-512.png",
                "sizes": "512x512",
                "type": "image/png",
            },
        ],
        "theme_color": "#0b2545",
        "background_color": "#0b2545",
        "display": "standalone",
    }
    dest.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate Netward Manager platform icons.")
    parser.add_argument("source", type=Path, help="Path to master artwork image")
    parser.add_argument(
        "--preview-dir",
        type=Path,
        default=None,
        help="Optional directory to export macOS 1024px preview PNG for visual inspection",
    )
    args = parser.parse_args()

    if not args.source.is_file():
        print(f"Source image not found: {args.source}", file=sys.stderr)
        return 1

    DESKTOP_ASSETS.mkdir(parents=True, exist_ok=True)
    FRONTEND_PUBLIC.mkdir(parents=True, exist_ok=True)

    source = Image.open(args.source)
    subject = extract_subject(source)

    # 1. macOS .icns (1024x1024 canvas, ~824x824 centered subject => ~9.76% margin, subtle shadow)
    macos_1024 = make_padded_icon(subject, 1024, padding_frac=100 / 1024, shadow=True)
    build_macos_icns(macos_1024, DESKTOP_ASSETS / "icon.icns")

    if args.preview_dir is not None:
        args.preview_dir.mkdir(parents=True, exist_ok=True)
        macos_1024.save(args.preview_dir / "macos_icon_1024.png", format="PNG", optimize=True)

    # 2. Windows .ico (16, 24, 32, 48, 64, 128, 256)
    save_ico(
        subject,
        DESKTOP_ASSETS / "icon.ico",
        sizes=[16, 24, 32, 48, 64, 128, 256],
        padding_frac=0.03,
    )

    # 3. Generic high-res desktop PNG (512x512 transparent rounded)
    desktop_png = resize_clean(subject, 512)
    desktop_png.save(DESKTOP_ASSETS / "icon.png", format="PNG", optimize=True)

    # 4. Web favicon & PWA / brand assets
    save_ico(
        subject,
        FRONTEND_PUBLIC / "favicon.ico",
        sizes=[16, 32, 48],
        padding_frac=0.0,
    )
    resize_clean(subject, 16, sharpen_small=True).save(
        FRONTEND_PUBLIC / "favicon-16x16.png", format="PNG", optimize=True
    )
    resize_clean(subject, 32, sharpen_small=True).save(
        FRONTEND_PUBLIC / "favicon-32x32.png", format="PNG", optimize=True
    )
    make_apple_touch_icon(source, 180).save(
        FRONTEND_PUBLIC / "apple-touch-icon.png", format="PNG", optimize=True
    )
    resize_clean(subject, 192).save(
        FRONTEND_PUBLIC / "icon-192.png", format="PNG", optimize=True
    )
    resize_clean(subject, 512).save(
        FRONTEND_PUBLIC / "icon-512.png", format="PNG", optimize=True
    )
    resize_clean(subject, 256).save(
        FRONTEND_PUBLIC / "brand-icon.png", format="PNG", optimize=True
    )
    write_webmanifest(FRONTEND_PUBLIC / "site.webmanifest")

    print("Generated all Netward Manager icon assets successfully.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
