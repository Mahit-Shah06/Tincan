from io import BytesIO
from pathlib import Path

from PIL import Image
from resvg_py import svg_to_bytes

HERE = Path(__file__).parent
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def drawn(size: int) -> Image.Image:
    svg = (HERE / "icon.svg").read_text(encoding="utf-8")
    return Image.open(BytesIO(bytes(svg_to_bytes(svg_string=svg, width=size, height=size)))).convert("RGBA")


drawn(512).save(HERE / "icon.png")
icons = [drawn(size) for size in SIZES]
icons[-1].save(HERE / "icon.ico", append_images=icons[:-1], sizes=[icon.size for icon in icons])
