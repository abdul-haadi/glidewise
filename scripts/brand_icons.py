"""Draw the Glidewise logo and write every icon the apps and README use.

    python scripts/brand_icons.py

Needs Pillow. The same shapes are written as SVG (assets/brand/*.svg) so the
README and the icons always match. Edit the geometry here, then run again.
"""

from __future__ import annotations

from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
S = 1024  # design grid; everything below is in these units

TOP, BOTTOM = (20, 184, 166), (67, 56, 202)  # teal-500 -> indigo-700
RADIUS = 228
# The pointer: tip up-left, like the Windows arrow.
POINTER = [(560, 292), (560, 712), (652, 622), (722, 772), (796, 738), (728, 590), (856, 590)]
# Two glide trails curving up into the tip: (start, control, end, width, opacity).
TRAILS = [
    ((176, 650), (330, 470), (508, 338), 60, 1.0),
    ((214, 806), (330, 700), (468, 622), 46, 0.55),
]


def quad(p0, p1, p2, n=64):
    return [
        (
            (1 - t) ** 2 * p0[0] + 2 * (1 - t) * t * p1[0] + t * t * p2[0],
            (1 - t) ** 2 * p0[1] + 2 * (1 - t) * t * p1[1] + t * t * p2[1],
        )
        for t in (i / n for i in range(n + 1))
    ]


def draw(size: int) -> Image.Image:
    k = 4  # supersample, then shrink for smooth edges
    big = size * k
    f = big / S
    bg = Image.new("RGBA", (big, big))
    # Diagonal gradient.
    v = Image.linear_gradient("L")  # 0 at the top, 255 at the bottom
    grad = Image.blend(v, v.rotate(90), 0.5).resize((big, big), Image.BILINEAR)  # top-left -> bottom-right
    a, b = Image.new("RGBA", (big, big), TOP + (255,)), Image.new("RGBA", (big, big), BOTTOM + (255,))
    bg = Image.composite(b, a, grad)
    mask = Image.new("L", (big, big))
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, big - 1, big - 1), RADIUS * f, fill=255)
    out = Image.new("RGBA", (big, big))
    out.paste(bg, mask=mask)

    marks = Image.new("RGBA", (big, big))
    d = ImageDraw.Draw(marks)
    trails = TRAILS if size > 24 else TRAILS[:1]  # one trail reads better at tray sizes
    for p0, p1, p2, w, alpha in trails:
        col = (255, 255, 255, int(255 * alpha))
        r = w * f / 2
        for x, y in quad(p0, p1, p2, n=600):  # stamped discs: smooth edges, round ends
            d.ellipse((x * f - r, y * f - r, x * f + r, y * f + r), fill=col)
    ptr = [(x * f, y * f) for x, y in POINTER]
    shadow = Image.new("RGBA", (big, big))
    ImageDraw.Draw(shadow).polygon([(x + 14 * f, y + 22 * f) for x, y in ptr], fill=(20, 16, 70, 110))
    shadow = shadow.filter(ImageFilter.GaussianBlur(18 * f))
    out.alpha_composite(Image.composite(shadow, Image.new("RGBA", (big, big)), mask))
    ImageDraw.Draw(marks).polygon(ptr, fill=(255, 255, 255, 255))
    out.alpha_composite(Image.composite(marks, Image.new("RGBA", (big, big)), mask))
    return out.resize((size, size), Image.LANCZOS)


def svg(wordmark: bool, dark: bool = False) -> str:
    trails = "".join(
        f'<path d="M{p0[0]} {p0[1]}Q{p1[0]} {p1[1]} {p2[0]} {p2[1]}" stroke="#fff" stroke-opacity="{o}" '
        f'stroke-width="{w}" stroke-linecap="round" fill="none"/>'
        for p0, p1, p2, w, o in TRAILS
    )
    pts = " ".join(f"{x},{y}" for x, y in POINTER)
    icon = (
        '<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">'
        f'<stop offset="0" stop-color="rgb{TOP}"/><stop offset="1" stop-color="rgb{BOTTOM}"/></linearGradient></defs>'
        f'<rect width="{S}" height="{S}" rx="{RADIUS}" fill="url(#g)"/>{trails}'
        f'<polygon points="{pts}" fill="#fff"/>'
    )
    if not wordmark:
        return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {S} {S}">{icon}</svg>\n'
    ink = "#f8fafc" if dark else "#0f172a"
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 3400 1024">'
        f"<g>{icon}</g>"
        f'<text x="1220" y="690" font-family="Segoe UI Variable Display, Segoe UI, Inter, system-ui, sans-serif" '
        f'font-size="560" font-weight="650" textLength="2060" lengthAdjust="spacingAndGlyphs" fill="{ink}">Glidewise</text></svg>\n'
    )


def main() -> None:
    brand = ROOT / "assets" / "brand"
    brand.mkdir(parents=True, exist_ok=True)
    (brand / "glidewise-icon.svg").write_text(svg(False), encoding="utf-8")
    (brand / "glidewise-logo-light.svg").write_text(svg(True), encoding="utf-8")
    (brand / "glidewise-logo-dark.svg").write_text(svg(True, dark=True), encoding="utf-8")

    master = draw(1024)
    master.save(brand / "glidewise-icon-1024.png")
    ico_sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    # Small sizes drawn on their own, not shrunk from 1024, so they stay crisp.
    frames = {n: draw(n) for n in ico_sizes}
    app = ROOT / "clients" / "windows-app"
    frames[256].save(
        app / "icons" / "icon.ico", sizes=[(n, n) for n in ico_sizes], append_images=[frames[n] for n in ico_sizes[:-1]]
    )
    draw(512).save(app / "icons" / "icon.png")
    draw(256).save(app / "ui" / "icon.png")
    linux = ROOT / "clients" / "linux" / "packaging" / "freefall.svg"  # file name kept: the AppImage refers to it
    if linux.exists():
        linux.write_text(svg(False), encoding="utf-8")
    mac = ROOT / "app" / "Resources" / "AppIcon.icns"
    if mac.exists():
        master.save(mac, format="ICNS")
    print("wrote", brand, app / "icons", mac if mac.exists() else "")


if __name__ == "__main__":
    main()
