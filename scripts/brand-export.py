#!/usr/bin/env python3
"""Peeper brand asset pipeline.

Usage (from the repo root):

    brand-export.py export            # PNGs, peeper.ico, installer BMPs (default)
    brand-export.py outline FONT.ttf  # regenerate wordmark + lockup SVGs from a font

Setup (never on C:):

    python -m venv E:\\Applications\\venvs\\peeper-brand
    E:\\Applications\\venvs\\peeper-brand\\Scripts\\pip install pillow resvg-py fonttools uharfbuzz

`export` needs pillow + resvg-py. `outline` also needs fonttools + uharfbuzz and
a copy of Nunito (variable, OFL) such as google/fonts ofl/nunito/Nunito[wght].ttf.
The outlined SVGs are committed, so the font is not needed to run `export`.
"""
import io
import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
PNG_DIR = BRAND / "png"
PNG_SIZES = (16, 24, 32, 48, 64, 128, 256, 512)
ICO_SIZES = (16, 24, 32, 48, 64, 256)
MONO_SIZES = (16, 24, 32)

INK_LIGHT = "#1B2230"   # wordmark on light backgrounds
INK_DARK = "#F1EFEA"    # wordmark on dark backgrounds
WEIGHT = 800            # Nunito ExtraBold
TRACKING = -0.01        # em
EM = 100.0              # wordmark units per em


def render(svg_path, px, fill=None):
    """Rasterise an SVG to a square RGBA PNG of `px` pixels. Returns PNG bytes."""
    import resvg_py

    svg = Path(svg_path).read_text(encoding="utf-8")
    if fill:
        svg = svg.replace('fill="#000000"', f'fill="{fill}"')
    return bytes(resvg_py.svg_to_bytes(svg_string=svg, width=px, height=px))


def export():
    PNG_DIR.mkdir(parents=True, exist_ok=True)
    mark = BRAND / "peeper-mark.svg"
    mono = BRAND / "peeper-mark-mono.svg"
    for px in PNG_SIZES:
        (PNG_DIR / f"peeper-mark-{px}.png").write_bytes(render(mark, px))
    for px in MONO_SIZES:  # tray icons: black for light taskbars, white for dark
        (PNG_DIR / f"peeper-mark-mono-black-{px}.png").write_bytes(render(mono, px))
        (PNG_DIR / f"peeper-mark-mono-white-{px}.png").write_bytes(render(mono, px, "#FFFFFF"))
    write_ico(BRAND / "peeper.ico", [(px, render(mark, px)) for px in ICO_SIZES])
    installer_art(mark)
    print(f"wrote {len(PNG_SIZES)} PNGs, {len(MONO_SIZES) * 2} mono PNGs, peeper.ico, installer BMPs")


INSTALLER = ROOT / "installer"
NAVY = (0x1E, 0x2A, 0x4A)


def installer_art(mark):
    """WixUI artwork: banner.bmp (493x58, top of inner pages) and dialog.bmp (493x312,
    Welcome/Finish). WixUI draws its text on the right of dialog.bmp and on the left of
    banner.bmp, so the art stays in the free areas (left 164 px, right 58 px)."""
    from PIL import Image

    def mark_img(px):
        return Image.open(io.BytesIO(render(mark, px))).convert("RGBA")

    banner = Image.new("RGB", (493, 58), (255, 255, 255))
    m = mark_img(44)
    banner.paste(m, (493 - 44 - 8, 7), m)
    banner.save(INSTALLER / "banner.bmp")

    dialog = Image.new("RGB", (493, 312), (255, 255, 255))
    dialog.paste(Image.new("RGB", (164, 312), NAVY), (0, 0))
    m = mark_img(112)
    dialog.paste(m, ((164 - 112) // 2, (312 - 112) // 2), m)
    dialog.save(INSTALLER / "dialog.bmp")


def write_ico(path, entries):
    """Write an ICO whose images are PNG-encoded (Windows Vista+). 256 is stored as 0."""
    head = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory, blobs = b"", b""
    for px, png in entries:
        b = 0 if px >= 256 else px
        directory += struct.pack("<BBBBHHII", b, b, 0, 0, 1, 32, len(png), offset)
        blobs += png
        offset += len(png)
    path.write_bytes(head + directory + blobs)


def outline(font_path):
    import uharfbuzz as hb
    from fontTools.pens.boundsPen import BoundsPen
    from fontTools.pens.svgPathPen import SVGPathPen
    from fontTools.pens.transformPen import TransformPen
    from fontTools.ttLib import TTFont
    from fontTools.varLib import instancer

    font = TTFont(font_path)
    font = instancer.instantiateVariableFont(font, {"wght": WEIGHT})
    buf = io.BytesIO()
    font.save(buf)
    face = hb.Face(buf.getvalue())
    hbfont = hb.Font(face)
    upem = face.upem
    hbbuf = hb.Buffer()
    hbbuf.add_str("Peeper")
    hbbuf.guess_segment_properties()
    hb.shape(hbfont, hbbuf, {"kern": True, "liga": False})
    order = font.getGlyphOrder()
    gs = font.getGlyphSet()
    s = EM / upem
    x = 0.0
    pen = SVGPathPen(gs, ntos=lambda v: f"{v:.2f}".rstrip("0").rstrip("."))
    bounds = BoundsPen(gs)
    for info, pos in zip(hbbuf.glyph_infos, hbbuf.glyph_positions):
        name = order[info.codepoint]
        t = (s, 0, 0, -s, x + pos.x_offset * s, 0)
        gs[name].draw(TransformPen(pen, t))
        gs[name].draw(TransformPen(bounds, t))
        x += pos.x_advance * s + TRACKING * EM
    x0, y0, x1, y1 = bounds.bounds
    d = pen.getCommands()
    cap = font["OS/2"].sCapHeight * s
    pad = 6.0
    wm_w, wm_h = (x1 - x0) + 2 * pad, (y1 - y0) + 2 * pad
    tx, ty = pad - x0, pad - y0  # shift so the ink box starts at (pad, pad)

    mark_inner = _inner(BRAND / "peeper-mark.svg")
    for tone, ink in (("light", INK_LIGHT), ("dark", INK_DARK)):
        (BRAND / f"peeper-wordmark-{tone}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {wm_w:.1f} {wm_h:.1f}" '
            f'width="{wm_w:.0f}" height="{wm_h:.0f}" role="img" aria-labelledby="t">\n'
            f'  <title id="t">Peeper</title>\n'
            f'  <path transform="translate({tx:.2f} {ty:.2f})" fill="{ink}" d="{d}"/>\n</svg>\n',
            encoding="utf-8",
        )
        # Lockup: 64-unit mark, wordmark scaled so cap height = 0.5 of the mark body,
        # cap band centred on the mark body (y 4.5..62.5 -> centre ~ 33.5).
        k = 0.52 * 64 / (cap)  # scale of wordmark units into lockup units
        gap = 14.0
        text_x = 64 + gap
        cap_centre = 33.5
        base_y = cap_centre + (cap * k) / 2
        total_w = text_x + (x1 - x0) * k + 2
        (BRAND / f"peeper-lockup-{tone}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total_w:.1f} 64" '
            f'width="{total_w * 2:.0f}" height="128" role="img" aria-labelledby="t">\n'
            f'  <title id="t">Peeper</title>\n'
            f'  <g>{mark_inner}</g>\n'
            f'  <path transform="translate({text_x - x0 * k:.2f} {base_y:.2f}) scale({k:.4f})" '
            f'fill="{ink}" d="{d}"/>\n</svg>\n',
            encoding="utf-8",
        )
    print("wrote wordmark + lockup SVGs (light + dark)")


def _inner(svg_path):
    svg = Path(svg_path).read_text(encoding="utf-8")
    body = re.search(r"<svg[^>]*>(.*)</svg>", svg, re.S).group(1)
    body = re.sub(r"<title.*?</title>|<!--.*?-->", "", body, flags=re.S)
    return re.sub(r"\s*\n\s*", "", body).strip()


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else "export"
    if cmd == "export":
        export()
    elif cmd == "outline" and len(sys.argv) == 3:
        outline(sys.argv[2])
    else:
        sys.exit(__doc__)
