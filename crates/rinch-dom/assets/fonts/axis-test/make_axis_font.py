"""Build the variable fixture face of the font-settings tests (#3380, #3381, #3449).

    uv run --no-project --with fonttools==4.67.0 python -I make_axis_font.py

Writes `RinchAxisTest.ttf` next to this file: "Rinch Axis Test", a variable
face generated rather than subset from a real font, so how each advance
moves along each axis is known by construction. 1000 units per em.

Two axes:

- `wght` 100-900, default 400, masters at 400 and 900: `space` is 250 units
  at 400 and 500 at 900 (so a `font-variation-settings` weight moves a tab
  stop, which is a number of the block's spaces); `a` is 500 and 700; `zero`
  is 400 and 600. Below 400 nothing moves.
- `opsz` 8-72, default 8, masters at 8 and 72: `a` is 500 units at 8 and
  1000 at 72, linearly between (so at opsz 20 it is 593.75); `zero` is 400
  and 800 (475 at opsz 20); the OS/2 x-height is 500 and 700 (537.5 at opsz
  20); the OS/2 typo ascender is 800 and 900 (818.75 at opsz 20, 834.375 at
  opsz 30), an MVAR `hasc` delta. `space` and `x` do not move.

So `ch` (the advance of `0`) moves along both axes, and `ex` (the OS/2
x-height) and `cap` along `opsz` (#3449, #3466). The face has no cap height,
so `cap` falls back to the ascent: the hhea ascender (800), as the face does
not set USE_TYPO_METRICS, moved by the `hasc` delta all the same, which
FreeType applies to the ascent however it was chosen (and Chrome 159 with
it). Both deltas are fractional between the masters, so a test sees whether
a reader rounds them to whole units, as FreeType does.

Glyphs: `.notdef` (empty), `space` (empty), `a`, `x` and `zero` (a box each;
`x` is 500 units on both axes, a character every host face draws, so a test
can tell this face from any other that answers it). An HVAR table carries
the advance deltas and an MVAR table the x-height's and typo ascender's, as
varLib builds them. The cap height is not set (0), as before.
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
ORDER = [".notdef", "space", "a", "x", "zero"]
CMAP = {0x20: "space", ord("a"): "a", ord("x"): "x", ord("0"): "zero"}
INKED = ("a", "x", "zero")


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


def master(space, a, zero, x_height, ascent):
    """One master: `space`, `a` and `zero` at these advances, `x` at 500, and
    this OS/2 x-height and typo ascender (`ascent`; the hhea ascender stays
    800, as the MVAR table has no tag for it).

    Every master has the same outline structure (a box per inked glyph), as
    interpolation needs; only the coordinates differ."""
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(ORDER)
    fb.setupCharacterMap(CMAP)
    fb.setupGlyf(
        {
            ".notdef": glyph(0),
            "space": glyph(0),
            "a": glyph(a),
            "x": glyph(500),
            "zero": glyph(zero),
        }
    )
    advances = {".notdef": 500, "space": space, "a": a, "x": 500, "zero": zero}
    fb.setupHorizontalMetrics({g: (w, 50 if g in INKED else 0) for g, w in advances.items()})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": FAMILY, "styleName": "Regular"})
    fb.setupOS2(
        sTypoAscender=ascent,
        sTypoDescender=-200,
        usWinAscent=800,
        usWinDescent=200,
        sxHeight=x_height,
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
        for file, location, space, a, zero, x_height, ascent in (
            ("default.ttf", {"Weight": 400, "Optical size": 8}, 250, 500, 400, 500, 800),
            ("heavy.ttf", {"Weight": 900, "Optical size": 8}, 500, 700, 600, 500, 800),
            ("large.ttf", {"Weight": 400, "Optical size": 72}, 250, 1000, 800, 700, 900),
        ):
            path = os.path.join(tmp, file)
            master(space, a, zero, x_height, ascent).save(path)
            source = SourceDescriptor()
            source.path, source.location = path, location
            doc.addSource(source)
        font, _, _ = varLib.build(doc)
    font.save(os.path.join(here, "RinchAxisTest.ttf"))


if __name__ == "__main__":
    main()
