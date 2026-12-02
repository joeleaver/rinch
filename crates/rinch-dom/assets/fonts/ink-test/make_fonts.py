"""Build the two fixture faces of the ink tests (#3148).

    uv run --no-project --with fonttools==4.67.0 python -I make_fonts.py

Writes `RinchInkTest.ttf` and `RinchInkTestBoxed.ttf` next to this file.
They are generated rather than subset from a real font, so every glyph's ink
is known by construction and no host font can stand in for one:

- `.notdef`: empty in "Rinch Ink Test", a box in "Rinch Ink Test Boxed".
- `A`, `B`: a box (ink).
- `x`: an EMPTY glyph with an advance. A character every host font draws,
  so a test can tell this face from any other that answers it.
- U+0301 COMBINING ACUTE ACCENT: an empty glyph (a blank mark).
- U+1D159 MUSICAL SYMBOL NULL NOTEHEAD: an empty glyph with an advance, as
  Noto Music and FreeSerif draw it.
- U+E000: a COLRv0 glyph whose layer is a box (ink); its own outline is a box.
- U+E001: a COLRv0 glyph whose layer is empty (no ink); its own outline is
  a box, which a renderer does not draw, as the colour glyph wins.
- U+E002: a COLRv0 glyph whose layer is a box painted in a fully
  transparent palette colour (no ink); its own outline is a box.
- space: empty.
"""

import os

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen


def box(pen):
    pen.moveTo((50, 0))
    pen.lineTo((50, 700))
    pen.lineTo((550, 700))
    pen.lineTo((550, 0))
    pen.closePath()


def glyph(draw=None):
    pen = TTGlyphPen(None)
    if draw is not None:
        draw(pen)
    return pen.glyph()


def build(path, family, notdef_inked):
    order = [
        ".notdef", "space", "A", "B", "x", "acutecomb", "nullnotehead",
        "colorbox", "colorblank", "colorclear", "layerbox", "layerblank",
    ]
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap({
        0x20: "space", 0x41: "A", 0x42: "B", 0x78: "x",
        0x301: "acutecomb", 0x1D159: "nullnotehead",
        0xE000: "colorbox", 0xE001: "colorblank", 0xE002: "colorclear",
    })
    inked = {"A", "B", "colorbox", "colorblank", "colorclear", "layerbox"}
    if notdef_inked:
        inked.add(".notdef")
    fb.setupGlyf({name: glyph(box if name in inked else None) for name in order})
    metrics = {name: (600, 50) for name in order}
    metrics["acutecomb"] = (0, 0)
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": family, "styleName": "Regular"})
    fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    fb.setupPost()
    fb.setupCPAL([[(1.0, 0.0, 0.0, 1.0), (0.0, 0.0, 0.0, 0.0)]])
    fb.setupCOLR({
        "colorbox": [("layerbox", 0)],
        "colorblank": [("layerblank", 0)],
        "colorclear": [("layerbox", 1)],
    }, version=0)
    fb.save(path)


here = os.path.dirname(os.path.abspath(__file__))
build(os.path.join(here, "RinchInkTest.ttf"), "Rinch Ink Test", False)
build(os.path.join(here, "RinchInkTestBoxed.ttf"), "Rinch Ink Test Boxed", True)
