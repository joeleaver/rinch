"""Build the variable fixture face of the font-settings tests (#3380, #3381).

    uv run --no-project --with fonttools==4.67.0 python -I make_axis_font.py

Writes `RinchAxisTest.ttf` next to this file: "Rinch Axis Test", a variable
face generated rather than subset from a real font, so how each advance
moves along each axis is known by construction. 1000 units per em.

Two axes, each moving one advance and nothing else:

- `wght` 100-900, default 400, masters at 400 and 900: `space` is 250 units
  at 400 and 500 at 900 (so a `font-variation-settings` weight moves a tab
  stop, which is a number of the block's spaces); `a` is 500 and 700. Below
  400 nothing moves.
- `opsz` 8-72, default 8, masters at 8 and 72: `a` is 500 units at 8 and
  1000 at 72, linearly between (so at opsz 20 it is 593.75); `space` and `x`
  do not move.

Glyphs: `.notdef` (empty), `space` (empty), `a` and `x` (a box each; `x` is
500 units on both axes, a character every host face draws, so a test can
tell this face from any other that answers it). An HVAR table carries the
advance deltas, as varLib builds it.
"""

import os
import tempfile

from fontTools.designspaceLib import (
    AxisDescriptor,
    DesignSpaceDocument,
    SourceDescriptor,
)
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools import varLib

FAMILY = "Rinch Axis Test"
ORDER = [".notdef", "space", "a", "x"]
CMAP = {0x20: "space", ord("a"): "a", ord("x"): "x"}


def glyph(width):
    """A box `width` units wide, 50 units in from each side; none if 0."""
    pen = TTGlyphPen(None)
    if width:
        pen.moveTo((50, 0))
        pen.lineTo((50, 500))
        pen.lineTo((width - 50, 500))
        pen.lineTo((width - 50, 0))
        pen.closePath()
    return pen.glyph()


def master(space, a):
    """One master: `space` and `a` at these advances, `x` at 500.

    Every master has the same outline structure (a box per inked glyph), as
    interpolation needs; only the coordinates differ."""
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(ORDER)
    fb.setupCharacterMap(CMAP)
    fb.setupGlyf(
        {".notdef": glyph(0), "space": glyph(0), "a": glyph(a), "x": glyph(500)}
    )
    advances = {".notdef": 500, "space": space, "a": a, "x": 500}
    fb.setupHorizontalMetrics({g: (w, 50 if g in ("a", "x") else 0) for g, w in advances.items()})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": FAMILY, "styleName": "Regular"})
    fb.setupOS2(
        sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200
    )
    fb.setupPost()
    return fb.font


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    doc = DesignSpaceDocument()
    for tag, name, lo, default, hi in (
        ("wght", "Weight", 100, 400, 900),
        ("opsz", "Optical size", 8, 8, 72),
    ):
        axis = AxisDescriptor()
        axis.tag, axis.name = tag, name
        axis.minimum, axis.default, axis.maximum = lo, default, hi
        doc.addAxis(axis)
    with tempfile.TemporaryDirectory() as tmp:
        for file, location, space, a in (
            ("default.ttf", {"Weight": 400, "Optical size": 8}, 250, 500),
            ("heavy.ttf", {"Weight": 900, "Optical size": 8}, 500, 700),
            ("large.ttf", {"Weight": 400, "Optical size": 72}, 250, 1000),
        ):
            path = os.path.join(tmp, file)
            master(space, a).save(path)
            source = SourceDescriptor()
            source.path, source.location = path, location
            doc.addSource(source)
        font, _, _ = varLib.build(doc)
    font.save(os.path.join(here, "RinchAxisTest.ttf"))


if __name__ == "__main__":
    main()
