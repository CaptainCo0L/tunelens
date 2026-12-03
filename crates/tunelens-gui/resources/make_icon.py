"""Draw the TuneLens icon: a lens over meter bars, in the app's dark theme colours.

    python -I make_icon.py      writes tunelens.ico (16-256 px) and icon-preview.png beside it

Each size is drawn on its own 8x canvas and scaled down, so small sizes stay crisp.
Requires Pillow.
"""

from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]

PANEL = (0x1B, 0x1E, 0x23, 255)  # theme.rs dark `panel`
RULE = (0x2E, 0x33, 0x3B, 255)  # dark `rule`
SIGNAL = (0x4F, 0xB3, 0xA9, 255)  # dark `signal` (teal)
CAUTION = (0xE3, 0xB3, 0x41, 255)  # dark `caution` (amber)
TEXT = (0xD7, 0xDA, 0xE0, 255)  # dark `text`


def draw(size: int) -> Image.Image:
    s = size * 8
    u = s / 32  # one unit = 1/32 of the icon
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    # Tile
    d.rounded_rectangle((u * 1, u * 1, u * 31, u * 31), radius=u * 7, fill=PANEL, outline=RULE, width=round(u))

    # Lens: centre and radius, up and left so the handle fits
    small = size <= 20
    cx, cy, r = (u * 13.5, u * 13.5, u * 10) if small else (u * 14, u * 14, u * 9)
    ring = u * (2.6 if size <= 24 else 2.2)

    # Handle, drawn first so the ring sits on top of its end
    hw = u * (3.4 if size <= 24 else 3.0)
    d.line((cx + r * 0.62, cy + r * 0.62, u * 26.5, u * 26.5), fill=TEXT, width=round(hw))
    d.ellipse((u * 26.5 - hw / 2, u * 26.5 - hw / 2, u * 26.5 + hw / 2, u * 26.5 + hw / 2), fill=TEXT)

    # Bars inside the lens, clipped to it: a little spectrum with an amber peak on the tallest
    inner = r - ring
    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).ellipse((cx - inner, cy - inner, cx + inner, cy + inner), fill=255)
    bars = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    b = ImageDraw.Draw(bars)
    heights = [0.6, 1.0] if small else [0.45, 0.8, 1.0, 0.6]
    n = len(heights)
    gap = u * (3.0 if small else 1.0)
    spread = 0.6 if small else 0.82
    left, right = cx - inner * spread, cx + inner * spread
    width = (right - left - gap * (n - 1)) / n
    floor, top = cy + inner, cy - inner * 0.72
    for i, h in enumerate(heights):
        x = left + i * (width + gap)
        y = floor - (floor - top) * h
        b.rectangle((x, y, x + width, floor), fill=SIGNAL)
        if h == 1.0:
            b.rectangle((x, y, x + width, y + u * 1.6), fill=CAUTION)
    img.paste(bars, (0, 0), mask)

    # Ring
    d.ellipse((cx - r, cy - r, cx + r, cy + r), outline=TEXT, width=round(ring))
    return img.resize((size, size), Image.LANCZOS)


def main() -> None:
    images = [draw(n) for n in SIZES]
    images[-1].save(HERE / "tunelens.ico", sizes=[(n, n) for n in SIZES], append_images=images[:-1])
    # Preview: every size, on dark and light backgrounds
    width = sum(SIZES) + 10 * (len(SIZES) + 1)
    sheet = Image.new("RGBA", (width, 2 * 256 + 30), (0, 0, 0, 0))
    for row, bg in enumerate([(0x16, 0x18, 0x1C, 255), (0xF4, 0xF5, 0xF7, 255)]):
        y0 = row * (256 + 10) + 10
        Image.Image.paste(sheet, Image.new("RGBA", (width, 256 + 10), bg), (0, y0 - 5))
        x = 10
        for img in images:
            sheet.alpha_composite(img, (x, y0 + 256 - img.height))
            x += img.width + 10
    sheet.save(HERE / "icon-preview.png")


if __name__ == "__main__":
    main()
