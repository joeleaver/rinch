"""Build the fixture face of the software painter's COLR tests (#3151).

    uv run --no-project --with fonttools==4.67.0 python -I make_colr_font.py

Writes `RinchColrTest.ttf` next to this file. It is generated rather than
subset from a real font, so every glyph's pixels are known by construction,
and no host font can stand in for one. The approach is the ink fixtures'
(#3148): fontTools' `FontBuilder`, fixed timestamps, so a rerun writes the
same bytes.

Units: 1000 per em, every advance 1000. Drawn at 100px, a font unit is a
tenth of a pixel. The outlines the paints use (none is mapped to a character):

- `box`: (100, 0)-(900, 800), an 80px square on the baseline.
- `left`: (100, 0)-(400, 800). `right`: (600, 0)-(900, 800).
- `small`: (0, 0)-(200, 200).
- `west`: (100, 0)-(600, 800). `east`: (400, 0)-(900, 800). They overlap
  over (400, 0)-(600, 800).

Palette 0: 0 red, 1 blue, 2 green, 3 grey (128, 128, 128), 4 steel
(51, 128, 204), 5 rose (153, 102, 102).

Every colour glyph's own outline is EMPTY, so a painter that falls back to
it draws nothing. COLRv1 glyphs (no v0 record):

- U+E100 `solid`: `box` filled red (ink).
- U+E101 `clear`: red `box` backdrop, blue `box` source, `clear` (blank).
- U+E102 `destout`: red `box` as backdrop and source, `dest_out` (blank).
- U+E103 `scale0`: `PaintScale(0, 0)` of a red `box` (blank).
- U+E104 `clipped`: a ClipBox over `left`, painting a red `right` (blank:
  the clip box and the clip glyph do not overlap).
- U+E105 `linear`: `box` filled by a linear gradient from red at x = 100 to
  blue at x = 900, pad.
- U+E106 `radial`: `box` filled by a radial gradient, red at the centre
  (500, 400) radius 0, to blue at radius 400, pad.
- U+E107 `sweep`: `box` filled by a sweep gradient about (500, 400), 0 to
  360 degrees counter-clockwise, red to blue.
- U+E108 `moved`: `small` filled red, translated by (500, 300).
- U+E109 `palette`: `box` filled green at alpha 0.5.
- U+E10A `foreground`: `box` filled in the foreground (0xFFFF).
- U+E10B `repeat`: as `linear` with stops red at x = 100 and blue at
  x = 300, `repeat`.
- U+E10C `reflect`: the same, `reflect`.
- U+E10D `multiply`: red `box` backdrop, grey `box` source, `multiply`.
- U+E10E `screen`: the same, `screen`.

Paints under a transform that collapses the plane, INSIDE the clip glyph
(`scale0` above wraps the PaintGlyph, so its clip collapses too). Each is
`box` filled by a `PaintScale(0, 0)` about the box's centre of a paint
(blank: a collapsed transform draws nothing):

- U+E111 `scale0_linear`: the `linear` gradient.
- U+E112 `scale0_radial`: the `radial` gradient.
- U+E113 `scale0_sweep`: the `sweep` gradient.
- U+E114 `scale0_solid`: red.
- U+E115 `scale0_repeat`: the `repeat` gradient.

Deep layers, for the painter's memory budget:

- U+E116 `nested`: 30 `src_over` composites, each one's source the next
  (so each level holds two layers at once, 60 in all), the innermost
  source a red `box`, every backdrop a blue `small` (ink).

Paint graphs skrifa cannot paint (#3155): a red `box` layer, then a
`PaintColrGlyph` of the glyph itself, a cycle skrifa reports after the red
box is drawn. A painter falls back to the glyph's outline, as Chrome does,
so these two are the exception to the empty outlines above:

- U+E117 `cycle`: its own outline is `box` (ink, in the text colour).
- U+E118 `cycle_blank`: its own outline is empty (blank).

A bare `fill` under a clip box (#3153): skrifa sends a `PaintGlyph` whose
child is a composite as `push_clip_glyph`, then each solid as `fill` of the
whole clip, not as `fill_glyph`:

- U+E119 `clip_fill`: a ClipBox over `box`, and `box` clipping a
  `src_over` composite of a red source over a blue backdrop, both solids
  filling the clip (ink, red). The Vello fork filled the clip box's
  rectangle without the glyph's transform, so away from the origin the
  fill missed the clip and the glyph drew blank.

More sweeps (#3592), each filling `box` red to blue about (500, 400):

- U+E11A `sweep_fill`: the 0 to 360 degree `sweep`, as the source of a
  `src_over` composite over a blue backdrop, under `box` as a clip glyph:
  skrifa sends it as a bare `fill`, not `fill_glyph`.
- U+E11B `sweep_transform`: the `sweep` under a `PaintTransform` about the
  centre, a quarter turn counter-clockwise after halving x (xx 0, yx 0.5,
  xy -1, yy 0): skrifa sends it as `fill_glyph` with a brush transform.
- U+E11C `sweep_start`: 90 to 270 degrees, pad: red from 0 to 90
  degrees, blue from 270 to 360.
- U+E11D `sweep_repeat`: 0 to 90 degrees, `repeat`.
- U+E11E `sweep_reflect`: 0 to 90 degrees, `reflect`.
- U+E12F `sweep_flat`: 90 to 90 degrees, pad: start and end coincide.

Blend modes (#3592): a steel `box` source over a rose `box` backdrop, in
each mode skrifa names (`multiply` and `screen` are above). The colours
are chosen so that no mode saturates every channel: a backdrop channel
under one minus the source's (red, green) and one over it (blue), so
`color_dodge` and `color_burn` both leave a channel off the rails:

- U+E120 `overlay`, U+E121 `darken`, U+E122 `lighten`, U+E123
  `color_dodge`, U+E124 `color_burn`, U+E125 `hard_light`, U+E126
  `soft_light`, U+E127 `difference`, U+E128 `exclusion`, U+E129 `hue`,
  U+E12A `saturation`, U+E12B `color`, U+E12C `luminosity`.

Clip boxes under transforms (#3592):

- U+E130 `clip_inner`: as `clip_fill`, but its ClipBox (300, 200)-(800,
  500) lies inside `box` and off its centre, so only the ClipBox decides
  where the red ends: red over the ClipBox, nothing elsewhere in `box`.
- U+E11F `clip_nested`: no ClipBox of its own; a `PaintScaleAroundCenter`
  by 0.5 about (500, 400) of a `PaintColrGlyph` of `clip_inner`, whose
  ClipBox is then pushed under the scale: red over (400, 300)-(650, 450).
- U+E12D `clip_nested_boxed`: the same, under a ClipBox of its own over
  (100, 0)-(500, 800), which crosses the inner one: red over (400, 300)-
  (500, 450).
- U+E12E `clip_unboxed`: `clip_fill` with no ClipBox: a composite of bare
  fills whose extent is the default one (red over `box`).

Porter-Duff composites (#3600), each a blue `east` source at alpha 0.6
over a red `west` backdrop at alpha 0.8, so that the backdrop alone, the
two together and the source alone each show (x 10..40, 40..60 and 60..90
at 100px), and the alphas tell the modes' arithmetic apart:

- U+E131 `pd_src`, U+E132 `pd_dest`, U+E133 `pd_src_atop`, U+E134
  `pd_dest_atop`, U+E135 `pd_plus`, U+E136 `pd_dest_over`, U+E137
  `pd_clear`.

A COLRv0 glyph (a base glyph record and its layers):

- U+E110 `v0`: `box` in blue, then `small` in the foreground.
"""

import os

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables import otTables as ot

P = ot.PaintFormat


def rect(x0, y0, x1, y1):
    def draw(pen):
        pen.moveTo((x0, y0))
        pen.lineTo((x0, y1))
        pen.lineTo((x1, y1))
        pen.lineTo((x1, y0))
        pen.closePath()

    return draw


OUTLINES = {
    "box": rect(100, 0, 900, 800),
    "left": rect(100, 0, 400, 800),
    "right": rect(600, 0, 900, 800),
    "small": rect(0, 0, 200, 200),
    "west": rect(100, 0, 600, 800),
    "east": rect(400, 0, 900, 800),
}

CHARS = {
    0xE100: "solid",
    0xE101: "clear",
    0xE102: "destout",
    0xE103: "scale0",
    0xE104: "clipped",
    0xE105: "linear",
    0xE106: "radial",
    0xE107: "sweep",
    0xE108: "moved",
    0xE109: "palette",
    0xE10A: "foreground",
    0xE10B: "repeat",
    0xE10C: "reflect",
    0xE10D: "multiply",
    0xE10E: "screen",
    0xE110: "v0",
    0xE111: "scale0_linear",
    0xE112: "scale0_radial",
    0xE113: "scale0_sweep",
    0xE114: "scale0_solid",
    0xE115: "scale0_repeat",
    0xE116: "nested",
    0xE117: "cycle",
    0xE118: "cycle_blank",
    0xE119: "clip_fill",
    0xE11A: "sweep_fill",
    0xE11B: "sweep_transform",
    0xE11C: "sweep_start",
    0xE11D: "sweep_repeat",
    0xE11E: "sweep_reflect",
    0xE11F: "clip_nested",
    0xE120: "overlay",
    0xE121: "darken",
    0xE122: "lighten",
    0xE123: "color_dodge",
    0xE124: "color_burn",
    0xE125: "hard_light",
    0xE126: "soft_light",
    0xE127: "difference",
    0xE128: "exclusion",
    0xE129: "hue",
    0xE12A: "saturation",
    0xE12B: "color",
    0xE12C: "luminosity",
    0xE12D: "clip_nested_boxed",
    0xE12E: "clip_unboxed",
    0xE12F: "sweep_flat",
    0xE130: "clip_inner",
    0xE131: "pd_src",
    0xE132: "pd_dest",
    0xE133: "pd_src_atop",
    0xE134: "pd_dest_atop",
    0xE135: "pd_plus",
    0xE136: "pd_dest_over",
    0xE137: "pd_clear",
}

# The blend glyphs and the composite mode each is named for.
BLENDS = {
    "overlay": "overlay",
    "darken": "darken",
    "lighten": "lighten",
    "color_dodge": "color_dodge",
    "color_burn": "color_burn",
    "hard_light": "hard_light",
    "soft_light": "soft_light",
    "difference": "difference",
    "exclusion": "exclusion",
    "hue": "hsl_hue",
    "saturation": "hsl_saturation",
    "color": "hsl_color",
    "luminosity": "hsl_luminosity",
}

# The Porter-Duff glyphs and the composite mode each is named for.
PORTER_DUFF = {
    "pd_src": "src",
    "pd_dest": "dest",
    "pd_src_atop": "src_atop",
    "pd_dest_atop": "dest_atop",
    "pd_plus": "plus",
    "pd_dest_over": "dest_over",
    "pd_clear": "clear",
}

# The colour glyphs with an outline of their own.
OWN_OUTLINES = {"cycle": OUTLINES["box"]}

NESTED_LEVELS = 30

FOREGROUND = 0xFFFF


def glyph(draw=None):
    pen = TTGlyphPen(None)
    if draw is not None:
        draw(pen)
    return pen.glyph()


def solid(index, alpha=1.0):
    return {"Format": P.PaintSolid, "PaletteIndex": index, "Alpha": alpha}


def fill(outline, paint):
    return {"Format": P.PaintGlyph, "Glyph": outline, "Paint": paint}


def composite(mode, source, backdrop):
    return {
        "Format": P.PaintComposite,
        "CompositeMode": mode,
        "SourcePaint": source,
        "BackdropPaint": backdrop,
    }


def line(extend, stops):
    return {
        "Extend": extend,
        "ColorStop": [
            {"StopOffset": o, "PaletteIndex": i, "Alpha": 1.0} for o, i in stops
        ],
    }


def linear(x0, x1, extend):
    # p2 straight above p0: the colour varies along x only.
    return {
        "Format": P.PaintLinearGradient,
        "ColorLine": line(extend, [(0.0, 0), (1.0, 1)]),
        "x0": x0, "y0": 400, "x1": x1, "y1": 400, "x2": x0, "y2": 1400,
    }


def radial():
    return {
        "Format": P.PaintRadialGradient,
        "ColorLine": line("pad", [(0.0, 0), (1.0, 1)]),
        "x0": 500, "y0": 400, "r0": 0, "x1": 500, "y1": 400, "r1": 400,
    }


def sweep(start=0.0, end=360.0, extend="pad"):
    return {
        "Format": P.PaintSweepGradient,
        "ColorLine": line(extend, [(0.0, 0), (1.0, 1)]),
        "centerX": 500, "centerY": 400, "startAngle": start, "endAngle": end,
    }


def about_centre(xx, yx, xy, yy, paint):
    # `PaintTransform` of the linear part (xx, yx, xy, yy) about the box's
    # centre (500, 400), which stays put.
    cx, cy = 500, 400
    return {
        "Format": P.PaintTransform,
        "Transform": {
            "xx": xx, "yx": yx, "xy": xy, "yy": yy,
            "dx": cx - (xx * cx + xy * cy), "dy": cy - (yx * cx + yy * cy),
        },
        "Paint": paint,
    }


def half_of(glyph):
    # `glyph` (a PaintColrGlyph, so its own ClipBox comes with it) scaled
    # by 0.5 about the box's centre.
    return {
        "Format": P.PaintScaleAroundCenter,
        "scaleX": 0.5, "scaleY": 0.5, "centerX": 500, "centerY": 400,
        "Paint": {"Format": P.PaintColrGlyph, "Glyph": glyph},
    }


def scale0(paint):
    # About the box's centre, so the collapse is not just a move to the
    # origin: every point of the plane lands on (500, 400).
    return {
        "Format": P.PaintScaleAroundCenter,
        "scaleX": 0.0, "scaleY": 0.0, "centerX": 500, "centerY": 400,
        "Paint": paint,
    }


def nested(levels):
    paint = fill("box", solid(0))
    for _ in range(levels):
        paint = composite("src_over", paint, fill("small", solid(1)))
    return paint


def cycle(name):
    return {
        "Format": P.PaintColrLayers,
        "Layers": [fill("box", solid(0)), {"Format": P.PaintColrGlyph, "Glyph": name}],
    }


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    order = [".notdef", "space"] + list(OUTLINES) + list(CHARS.values())
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(order)
    cmap = {0x20: "space"}
    cmap.update(CHARS)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf({name: glyph(OUTLINES.get(name) or OWN_OUTLINES.get(name)) for name in order})
    # Each left side bearing is its outline's xMin, as a font compiler
    # writes it: a TrueType scaler places the outline by the bearing (the
    # phantom points), so any other value would move it.
    glyf = fb.font["glyf"]
    fb.setupHorizontalMetrics({
        name: (1000, getattr(glyf[name], "xMin", 0)) for name in order
    })
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": "Rinch Colr Test", "styleName": "Regular"})
    fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    fb.setupPost()
    fb.updateHead(created=0, modified=0)
    fb.font.recalcTimestamp = False

    fb.setupCPAL([[
        (1.0, 0.0, 0.0, 1.0),
        (0.0, 0.0, 1.0, 1.0),
        (0.0, 1.0, 0.0, 1.0),
        (128 / 255, 128 / 255, 128 / 255, 1.0),
        (51 / 255, 128 / 255, 204 / 255, 1.0),
        (153 / 255, 102 / 255, 102 / 255, 1.0),
    ]])
    red_box = fill("box", solid(0))
    grey_box = fill("box", solid(3))
    steel_box = fill("box", solid(4))
    rose_box = fill("box", solid(5))
    blends = {name: composite(mode, steel_box, rose_box) for name, mode in BLENDS.items()}
    east_blue = fill("east", solid(1, 0.6))
    west_red = fill("west", solid(0, 0.8))
    porter_duff = {
        name: composite(mode, east_blue, west_red) for name, mode in PORTER_DUFF.items()
    }
    fb.setupCOLR(
        {
            "solid": red_box,
            "clear": composite("clear", fill("box", solid(1)), red_box),
            "destout": composite("dest_out", red_box, red_box),
            "scale0": {"Format": P.PaintScale, "scaleX": 0.0, "scaleY": 0.0, "Paint": red_box},
            "clipped": fill("right", solid(0)),
            "linear": fill("box", linear(100, 900, "pad")),
            "radial": fill("box", radial()),
            "sweep": fill("box", sweep()),
            "moved": {"Format": P.PaintTranslate, "dx": 500, "dy": 300,
                      "Paint": fill("small", solid(0))},
            "palette": fill("box", solid(2, 0.5)),
            "foreground": fill("box", solid(FOREGROUND)),
            "repeat": fill("box", linear(100, 300, "repeat")),
            "reflect": fill("box", linear(100, 300, "reflect")),
            "multiply": composite("multiply", grey_box, red_box),
            "screen": composite("screen", grey_box, red_box),
            "v0": [("box", 1), ("small", FOREGROUND)],
            "scale0_linear": fill("box", scale0(linear(100, 900, "pad"))),
            "scale0_radial": fill("box", scale0(radial())),
            "scale0_sweep": fill("box", scale0(sweep())),
            "scale0_solid": fill("box", scale0(solid(0))),
            "scale0_repeat": fill("box", scale0(linear(100, 300, "repeat"))),
            "nested": nested(NESTED_LEVELS),
            "cycle": cycle("cycle"),
            "cycle_blank": cycle("cycle_blank"),
            "clip_fill": fill("box", composite("src_over", solid(0), solid(1))),
            "sweep_fill": fill("box", composite("src_over", sweep(), solid(1))),
            "sweep_transform": fill("box", about_centre(0.0, 0.5, -1.0, 0.0, sweep())),
            "sweep_start": fill("box", sweep(90.0, 270.0)),
            "sweep_repeat": fill("box", sweep(0.0, 90.0, "repeat")),
            "sweep_reflect": fill("box", sweep(0.0, 90.0, "reflect")),
            "sweep_flat": fill("box", sweep(90.0, 90.0)),
            "clip_inner": fill("box", composite("src_over", solid(0), solid(1))),
            "clip_nested": half_of("clip_inner"),
            "clip_nested_boxed": half_of("clip_inner"),
            "clip_unboxed": fill("box", composite("src_over", solid(0), solid(1))),
            **blends,
            **porter_duff,
        },
        clipBoxes={
            "clipped": (100, 0, 400, 800),
            "clip_fill": (100, 0, 900, 800),
            "clip_inner": (300, 200, 800, 500),
            "clip_nested_boxed": (100, 0, 500, 800),
        },
    )
    fb.save(os.path.join(here, "RinchColrTest.ttf"))


if __name__ == "__main__":
    main()
