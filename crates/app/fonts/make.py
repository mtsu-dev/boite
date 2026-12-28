"""Makes the fonts of this folder from those of the Svelte interface: python make.py <packages/ui folder>

Needs fonttools, brotli, skia-pathops and bun. The text faces are its own, out of their woff2 wrapping. The icons are Lucide's
lines (ISC licence), drawn at the weight the interface gives them and named by letters of the private use area in the
order of ICONS, which `icon` in src/theme.rs repeats. The marks of the providers follow at U+E100, a letter for each
path of `provider-logos.ts` in the order of LOGOS, which src/logo.rs repeats with their colours. Those of what a project is
made with are at U+E200, in the order of `tech-icons.ts`, which src/tech.rs repeats.
"""

import json, re, subprocess, sys
from pathlib import Path

import pathops
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path
from fontTools.ttLib import TTFont

ICONS = """arrow-left arrow-right plus panel-left-close panel-left-open chevron-right chevron-down chevron-up copy
check rotate-ccw arrow-up arrow-down square square-terminal brain hand zap circle-exclamation-point x list-filter
search folder-plus folder git-pull-request git-merge git-pull-request-closed pull-request-failed clock-3 pencil
git-branch git-fork archive pin moon ellipsis sparkles trash bot check-check paperclip star refresh-cw at-sign
square-slash folder-up hash inbox file-text lock-open play file-pen list-checks ban minimize-2 star-filled zap-filled workflow
file globe wrench triangle-exclamation-point shield-check shield-x file-diff flask-conical image
gauge settings house sliders-horizontal palette keyboard key-round plug chart-column monitor stethoscope cpu
circle-arrow-down message-circle-question-mark circle-check info external-link panel-right-open panel-right-close
maximize-2 folder-tree git-compare message-square messages-square users-round circle circle-dashed rotate-ccw-clock columns-2 rows-2
arrow-right-left alarm-clock mic laptop smartphone tablet apple server server-cog hard-drive database cloud router gamepad-2 tv
import save download minus layout-grid lock book-open bug credit-card layers mail telescope bell bell-ring wallet pin-off
building-complex user-round circle-dot siren scan-eye text-wrap zoom-in zoom-out scan cookie
picture-in-picture-2 eye-off list-x arrow-right-to-line square-x folder-search panels-top-left
pause link handshake languages tag
venetian-mask folder-open
film eighth-note split calendar-clock arrows-to-axis-dashed-horizontal code-xml
chevron-left eye shield-exclamation-point activity
 merge webhook undo-2
 puzzle messages-square message-square-plus list-todo square-check bot-message-square mouse-pointer-click paintbrush shield-check app-window whip
 blocks mouse-pointer-2 pen-tool arrow-up-right camera power rotate-cw-square audio-lines
 folder-archive message-square-dashed loader-circle grip-vertical folder-x cloud-off radar pencil-line
 message-circle volume-x panel-right file-image target repeat rotate-cw shield-question-mark
 lamp-desk sun
 timer hourglass ruler timer-off clock-fading clipboard-paste scan-line""".split()
LOGOS = "claude codex opencode pi grok mistral openrouter muse dsh nexus".split()
# A pull request whose checks fail says it with the exclamation mark of the wave, in the place of its second branch.
OURS = {"pull-request-failed": [["circle", {"cx": "6", "cy": "6", "r": "3"}], ["path", {"d": "M6 9v12"}],
                                ["path", {"d": "M17 4v9.5"}], ["path", {"d": "M17 19.4v.4"}]],
        "whip": [["path", {"d": "m3 18.5 5-5 3 3-5 5zM10 14.5c-3-5-1-12 4-12 6 0 8 7 3 8-3 1-5-2-2-4 3-2 7 1 6 5"}]]}
FACES = """Inter-latin Inter-latin-ext GeistMono-latin GeistMono-latin-ext GeistMono-rest NotoSansSymbols2-pictographs
AtkinsonHyperlegibleNext-latin AtkinsonHyperlegibleNext-latin-ext IBMPlexSans-latin IBMPlexSans-latin-ext
SourceSans3-latin SourceSans3-latin-ext JetBrainsMono-latin JetBrainsMono-latin-ext"""
WEIGHT, EM, BOX = 1.75, 1000, 24

ui, here = Path(sys.argv[1]), Path(__file__).parent
for name in FACES.split():
    font = TTFont(ui / f"public/fonts/{name}.woff2")
    font.flavor = None
    # A page whose letters are set closer has no joined signs: `-->` stays three of them.
    for record in font["GSUB"].table.FeatureList.FeatureRecord if name.startswith("Inter") else ():
        if record.FeatureTag in ("calt", "liga", "clig"):
            record.Feature.LookupListIndex, record.Feature.LookupCount = [], 0
    font.save(here / f"{name}.ttf")


def lines(kind, at):
    """The path of one SVG shape."""
    n = {key: float(value) for key, value in at.items() if re.fullmatch(r"-?[\d.]+", str(value))}
    if kind == "path":
        return at["d"]
    if kind == "line":
        return f"M{n['x1']} {n['y1']}L{n['x2']} {n['y2']}"
    if kind in ("circle", "ellipse"):
        x, y = n.get("r") or n["rx"], n.get("r") or n["ry"]
        return f"M{n['cx'] - x} {n['cy']}a{x} {y} 0 1 0 {2 * x} 0a{x} {y} 0 1 0 {-2 * x} 0z"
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
    if not (shapes := OURS.get(name)):
        source = (ui / f"node_modules/@lucide/svelte/dist/icons/{name.removesuffix('-filled')}.svelte").read_text()
        shapes, _ = json.JSONDecoder().raw_decode(source.split('"node": ', 1)[1])
    path = pathops.Path()
    for kind, at in shapes:
        parse_path(lines(kind, at), path.getPen())
    inside = pathops.Path(path)
    path.stroke(WEIGHT, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    if name.endswith("-filled"):
        path = pathops.op(path, inside, pathops.PathOp.UNION)
    path.convertConicsToQuads()
    path.simplify()
    pen = TTGlyphPen(None)
    path.draw(TransformPen(Cu2QuPen(pen, 1, reverse_direction=True), (scale, 0, 0, -scale, 0, EM)))
    glyphs[name] = pen.glyph()

read = f"""import {{ providerLogoOf }} from '{ui.resolve()}/src/lib/provider-logos.ts';
console.log(JSON.stringify({json.dumps(LOGOS)}.map((id) => providerLogoOf(id))));"""
logos = json.loads(subprocess.run(["bun", "-e", read], check=True, capture_output=True, text=True).stdout)
marks = []
for name, logo in zip(LOGOS, logos):
    left, top, width, height = map(float, logo["viewBox"].split())
    scale = EM / max(width, height)
    # In the middle of its square, as an `svg` puts what is not one.
    by = ((EM - width * scale) / 2 - left * scale, EM - (EM - height * scale) / 2 + top * scale)
    for number, shape in enumerate(logo["paths"]):
        path = pathops.Path()
        parse_path(shape["d"], path.getPen())
        path.fillType = pathops.FillType.EVEN_ODD if shape.get("evenOdd") else pathops.FillType.WINDING
        path.convertConicsToQuads()
        path.simplify()
        pen = TTGlyphPen(None)
        path.draw(TransformPen(Cu2QuPen(pen, 1, reverse_direction=True), (scale, 0, 0, -scale, *by)))
        glyphs[f"{name}-{number}"] = pen.glyph()
        marks.append(f"{name}-{number}")

read = f"import {{ techGlyphs }} from '{ui.resolve()}/src/lib/tech-icons.ts'; console.log(JSON.stringify(techGlyphs));"
made = json.loads(subprocess.run(["bun", "-e", read], check=True, capture_output=True, text=True).stdout)
for name, mark in made.items():
    path = pathops.Path()
    parse_path(mark["path"], path.getPen())
    path.convertConicsToQuads()
    path.simplify()
    pen = TTGlyphPen(None)
    path.draw(TransformPen(Cu2QuPen(pen, 1, reverse_direction=True), (EM / BOX, 0, 0, -EM / BOX, 0, EM)))
    glyphs[f"tech-{name}"] = pen.glyph()

font = FontBuilder(EM, isTTF=True)
font.setupGlyphOrder(list(glyphs))
letters = [(0xE000, ICONS), (0xE100, marks), (0xE200, [f"tech-{name}" for name in made])]
font.setupCharacterMap({first + number: name for first, names in letters for number, name in enumerate(names)})
font.setupGlyf(glyphs)
# A reader moves each glyph to its left bearing: without it, every icon starts at the edge of its square.
font.setupHorizontalMetrics({name: (EM, getattr(glyph, 'xMin', 0)) for name, glyph in font.font['glyf'].glyphs.items()})
font.setupHorizontalHeader(ascent=EM, descent=0)
font.setupNameTable({"familyName": "Boite Icons", "styleName": "Regular"})
font.setupOS2(sTypoAscender=EM, sTypoDescender=0, usWinAscent=EM, usWinDescent=0)
font.setupPost()
font.save(here / "Icons.ttf")
