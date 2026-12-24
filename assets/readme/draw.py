import re
from math import cos, pi, sin
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

HERE = Path(__file__).parent
ROOT = HERE.parent.parent
STITCH = (ROOT / "app/src/stitch.rs").read_text(encoding="utf-8")
FONT = TTFont(ROOT / "app/assets/fonts/Gabarito-ExtraBold.ttf")

CLOTH, CLOTH_DARK, NAVY, RED, CREAM, PAPER = "#FAE086", "#F3D26B", "#1D3F94", "#D42A2E", "#FFF1BE", "#FCFBFF"


def block(name: str) -> str:
    return re.search(rf"const {name}.*?= \[(.*?)\n\];", STITCH, re.S)[1]


LETTERS = [[int(n, 16) for n in re.findall(r"0x(\w+)", row)] for row in re.findall(r"\[(.*?)\]", block("LETTERS"))]
CREATURES = [re.findall(r'"(.*?)"', creature) for creature in re.findall(r"\[(.*?)\]", block("CREATURES"), re.S)]


def cross(x: float, y: float, cell: float) -> str:
    a, b = cell * 0.14, cell * 0.86
    return f"M{x + a:.1f} {y + a:.1f}l{b - a:.1f} {b - a:.1f}m0 {a - b:.1f}l{a - b:.1f} {b - a:.1f}"


def columns(text: str) -> list[int]:
    drawn = []
    for letter in text:
        used = [column for column in LETTERS[ord(letter) - 32]]
        while used and not used[0]:
            used.pop(0)
        while used and not used[-1]:
            used.pop()
        drawn += (used or [0, 0]) + [0]
    return drawn[:-1]


def sewn(text: str, x: float, y: float, cell: float, color: str) -> str:
    shapes = []
    for n, column in enumerate(columns(text)):
        for row in range(8):
            if column >> row & 1:
                delay = n * 0.055 + (row if n % 2 == 0 else 7 - row) * 0.006
                path = cross(x + n * cell, y + row * cell, cell)
                shapes.append(f'<path class="x" style="animation-delay:{delay:.2f}s" d="{path}"/>')
    return f'<g fill="none" stroke="{color}" stroke-width="{cell * 0.36:.1f}" stroke-linecap="round">{"".join(shapes)}</g>'


def text(words: str, x: float, y: float, size: float, color: str, anchor: float = 0.5) -> str:
    glyphs, widths, names = FONT.getGlyphSet(), FONT["hmtx"], FONT.getBestCmap()
    scale = size / FONT["head"].unitsPerEm
    x -= sum(widths[names[ord(c)]][0] for c in words) * scale * anchor
    pen = SVGPathPen(glyphs, ntos=lambda n: f"{n:.1f}".rstrip("0").rstrip("."))
    for letter in words:
        name = names[ord(letter)]
        glyphs[name].draw(TransformPen(pen, (scale, 0, 0, -scale, x, y)))
        x += widths[name][0] * scale
    return f'<path fill="{color}" d="{pen.getCommands()}"/>'


def patch(x: float, y: float, side: float, creature: int, felt: str, trim: str, threads: dict[str, str]) -> str:
    reach = side / 2
    rim = "".join(
        f"M{cos(a) * reach * 0.87:.1f} {sin(a) * reach * 0.87:.1f}L{cos(a + 0.05) * reach:.1f} {sin(a + 0.05) * reach:.1f}"
        for a in (n / 84 * 2 * pi for n in range(84))
    )
    cell = side * 0.6 / 13
    colored: dict[str, str] = {}
    for row, line in enumerate(CREATURES[creature]):
        for column in range(13):
            away = abs(column - 6)
            mark = line[len(line) - 1 - away] if len(line) > away else "."
            if mark != ".":
                place = cross((column - 6.5) * cell, (row - 6.2) * cell, cell)
                colored[mark] = colored.get(mark, "") + place
    marks = "".join(f'<path stroke="{threads[mark]}" d="{path}"/>' for mark, path in colored.items())
    return (
        f'<g transform="translate({x} {y})"><circle cx="3" cy="7" r="{reach}" fill="#14204A" opacity=".18"/>'
        f'<circle r="{reach * 0.98:.1f}" fill="{felt}"/><g fill="none" stroke-linecap="round">'
        f'<path stroke="{trim}" stroke-width="{side * 0.036:.1f}" d="{rim}"/>'
        f'<g stroke-width="{cell * 0.42:.1f}">{marks}</g></g></g>'
    )


STYLE = """
.x{animation:sew .28s both cubic-bezier(.3,1.6,.6,1);transform-box:fill-box;transform-origin:center}
.yarn{stroke-dasharray:1;animation:pull 2.6s both cubic-bezier(.6,0,.2,1)}
.late{animation:show .6s 1.7s both}
.go{offset-path:path("PATH");offset-rotate:0deg;animation:go 5.5s 2.8s infinite both cubic-bezier(.5,0,.5,1)}
.back{animation-name:back;animation-delay:5.5s}
@keyframes sew{from{opacity:0;transform:scale(.2)}}
@keyframes pull{from{stroke-dashoffset:1}to{stroke-dashoffset:0}}
@keyframes show{from{opacity:0}}
@keyframes go{0%{offset-distance:0%;opacity:0}8%{opacity:1}44%{opacity:1}50%,100%{offset-distance:100%;opacity:0}}
@keyframes back{0%{offset-distance:100%;opacity:0}8%{opacity:1}44%{opacity:1}50%,100%{offset-distance:0%;opacity:0}}
@media (prefers-reduced-motion:reduce){.x,.yarn,.late{animation:none}.yarn{stroke-dasharray:none}.go{display:none}}
"""

ORANGE = {"a": "#F08A24", "b": "#FFF3DC", "c": "#F3A0B4", "l": "#B95A10", "k": "#1B1730"}
BLUE = {"a": "#62B6CF", "b": "#E6F7FB", "c": "#F5B53C", "l": "#35809A", "k": "#1B1730"}


def banner() -> str:
    wide, high, cell = 1200, 440, 18.5
    yarn = "M196 250C330 430 470 396 600 396S870 430 1004 250"
    title = columns("Tincan")
    left = (wide - len(title) * cell) / 2
    weave = (
        '<pattern id="w" width="12" height="12" patternUnits="userSpaceOnUse">'
        f'<path fill="{CLOTH}" d="M0 0h12v12H0z"/><path fill="{CLOTH_DARK}" opacity=".55" d="M0 0h6v6H0zM6 6h6v6H6z"/></pattern>'
    )
    file = (
        f'<g class="go"><rect x="-19" y="-23" width="38" height="46" rx="7" fill="{PAPER}"/>'
        f'<rect x="-14" y="-18" width="28" height="36" rx="4" fill="none" stroke="{NAVY}" stroke-width="2.4" stroke-dasharray="5 4"/></g>'
    )
    word = (
        f'<g class="go back"><rect x="-32" y="-18" width="64" height="36" rx="18" fill="{NAVY}"/>'
        f'<path stroke="{CREAM}" stroke-width="7" stroke-linecap="round" d="M-15 0h.1M0 0h.1M15 0h.1"/></g>'
    )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {wide} {high}" role="img" aria-label="Tincan. Straight from you to them.">'
        f"<style>{STYLE.replace('PATH', yarn)}</style><defs>{weave}</defs>"
        f'<rect width="{wide}" height="{high}" rx="28" fill="url(#w)"/>'
        f'<rect x="13" y="13" width="{wide - 26}" height="{high - 26}" rx="18" fill="none" stroke="{RED}" stroke-width="4" stroke-linecap="round" stroke-dasharray="15 11"/>'
        f'<path class="yarn" pathLength="1" d="{yarn}" fill="none" stroke="#7E1216" stroke-width="11" stroke-linecap="round" opacity=".25" transform="translate(2 6)"/>'
        f'<path class="yarn" pathLength="1" d="{yarn}" fill="none" stroke="{RED}" stroke-width="10" stroke-linecap="round"/>'
        f"{file}{word}"
        f"{patch(158, 196, 196, 0, '#1F4FA8', '#F4F1EA', ORANGE)}{patch(1042, 196, 196, 1, '#C4283A', '#F6C945', BLUE)}"
        f"{sewn('Tincan', left, 74, cell, RED)}"
        f'<g class="late">{text("Files, chat, calls and screens.", wide / 2, 286, 37, "#14204A")}'
        f'{text("Straight from you to them.", wide / 2, 332, 37, "#14204A")}</g></svg>'
    )


def button(name: str, about: str, felt: str, ink: str) -> str:
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 280 92">'
        f'<rect y="4" width="280" height="88" rx="20" fill="#14204A" opacity=".25"/><rect width="280" height="88" rx="20" fill="{felt}"/>'
        f'<rect x="7" y="7" width="266" height="74" rx="14" fill="none" stroke="{ink}" stroke-width="2.6" stroke-linecap="round" stroke-dasharray="9 7" opacity=".75"/>'
        f"{text(name, 140, 45, 31, ink)}{text(about, 140, 68, 16, ink)}</svg>"
    )


BUTTONS = [
    ("windows", "Windows", "10 and 11", "#1F4FA8", "#FFF1BE"),
    ("linux", "Linux", "Wayland and X11", "#1E6B4C", "#FFF1BE"),
    ("macos", "macOS", "Apple silicon", "#5B2F73", "#FFE3E9"),
    ("android", "Android", "11 and newer", "#C4283A", "#FFF1BE"),
]

if __name__ == "__main__":
    (HERE / "banner.svg").write_text(banner(), encoding="utf-8")
    for name, *rest in BUTTONS:
        (HERE / f"{name}.svg").write_text(button(*rest), encoding="utf-8")
