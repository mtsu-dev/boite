"""Makes the fonts of this folder from those of the Svelte interface: python make.py <packages/ui folder>

Needs fonttools, brotli and skia-pathops. The text faces are its own, out of their woff2 wrapping. The icons are Lucide's
lines (ISC licence), drawn at the weight the interface gives them and named by letters of the private use area in the
order of ICONS, which `icon` in src/theme.rs repeats.
"""

import json, re, sys
from pathlib import Path

import pathops
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path
from fontTools.ttLib import TTFont

ICONS = """arrow-left arrow-right plus panel-left-close panel-left-open chevron-right chevron-down chevron-up copy check
rotate-ccw arrow-up arrow-down square square-terminal brain hand zap circle-exclamation-point x pencil git-fork
git-pull-request git-merge git-pull-request-closed workflow file file-text file-pen search globe bot wrench triangle-exclamation-point
shield-check shield-x file-diff flask-conical image""".split()
FACES = "Inter-latin Inter-latin-ext GeistMono-latin GeistMono-latin-ext GeistMono-rest NotoSansSymbols2-pictographs"
WEIGHT, EM, BOX = 1.75, 1000, 24

ui, here = Path(sys.argv[1]), Path(__file__).parent
for name in FACES.split():
    font = TTFont(ui / f"public/fonts/{name}.woff2")
    font.flavor = None
    font.save(here / f"{name}.ttf")


def lines(kind, at):
    """The path of one SVG shape."""
    n = {key: float(value) for key, value in at.items() if re.fullmatch(r"-?[\d.]+", str(value))}
    if kind == "path":
        return at["d"]
    if kind == "line":
        return f"M{n['x1']} {n['y1']}L{n['x2']} {n['y2']}"
    if kind == "circle":
        r = n["r"]
        return f"M{n['cx'] - r} {n['cy']}a{r} {r} 0 1 0 {2 * r} 0a{r} {r} 0 1 0 {-2 * r} 0z"
    if kind == "rect":
        x, y, w, h, r = n["x"], n["y"], n["width"], n["height"], n.get("rx", 0)
        arc = f"a{r} {r} 0 0 1"
        return (f"M{x + r} {y}h{w - 2 * r}{arc} {r} {r}v{h - 2 * r}{arc} {-r} {r}h{2 * r - w}{arc} {-r} {-r}"
                f"v{2 * r - h}{arc} {r} {-r}z")
    if kind in ("polyline", "polygon"):
        return "M" + at["points"] + ("z" if kind == "polygon" else "")
    raise ValueError(kind)


glyphs, scale = {".notdef": TTGlyphPen(None).glyph()}, EM / BOX
for name in ICONS:
    source = (ui / f"node_modules/@lucide/svelte/dist/icons/{name}.svelte").read_text()
    shapes, _ = json.JSONDecoder().raw_decode(source.split('"node": ', 1)[1])
    path = pathops.Path()
    for kind, at in shapes:
        parse_path(lines(kind, at), path.getPen())
    path.stroke(WEIGHT, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    path.convertConicsToQuads()
    path.simplify()
    pen = TTGlyphPen(None)
    path.draw(TransformPen(Cu2QuPen(pen, 1, reverse_direction=True), (scale, 0, 0, -scale, 0, EM)))
    glyphs[name] = pen.glyph()

font = FontBuilder(EM, isTTF=True)
font.setupGlyphOrder(list(glyphs))
font.setupCharacterMap({0xE000 + number: name for number, name in enumerate(ICONS)})
font.setupGlyf(glyphs)
# A reader moves each glyph to its left bearing: without it, every icon starts at the edge of its square.
font.setupHorizontalMetrics({name: (EM, getattr(glyph, 'xMin', 0)) for name, glyph in font.font['glyf'].glyphs.items()})
font.setupHorizontalHeader(ascent=EM, descent=0)
font.setupNameTable({"familyName": "Boite Icons", "styleName": "Regular"})
font.setupOS2(sTypoAscender=EM, sTypoDescender=0, usWinAscent=EM, usWinDescent=0)
font.setupPost()
font.save(here / "Icons.ttf")
