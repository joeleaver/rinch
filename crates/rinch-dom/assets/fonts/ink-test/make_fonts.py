"""Build the fixture faces of the ink tests (#3148).

    uv run --no-project --with fonttools==4.67.0 python -I make_fonts.py

Writes `RinchInkTest.ttf`, `RinchInkTestBoxed.ttf`, `RinchInkTestCbdt.ttf`,
`RinchInkTestSbix.ttf`, `RinchInkTestCcmp.ttf`, `RinchInkTestVs.ttf` and
`RinchInkTestScript.ttf` next to this file. They are generated rather than
subset from a real font, so every glyph's ink is known by construction and no
host font can stand in for one.

"Rinch Ink Test" and "Rinch Ink Test Boxed" (a version 1 COLR table, holding
v0 base glyph records beside the v1 ones):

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
- U+E003: a COLRv1-only glyph (no v0 record) painting a box in an opaque
  colour, over an EMPTY base outline. Both painters draw the v1 paint (ink;
  the software painter through its COLR painter, #3151).
- U+E004: the same COLRv1 paint over a boxed base outline (ink in both).
- U+E005: a COLRv1-only glyph painting `hugebox`, a 3 em square, in an
  opaque colour, over an EMPTY base outline. Ink at 16px; at 512px its
  raster (1536 x 1536) is past the software COLR painter's pixel cap, which
  then draws nothing (`Colr::OverLimit`).
- U+E006: `tinybox`, a 20 x 20 unit square (0.32 px a side at 16px): no
  pixel it covers reaches the least alpha that counts as ink (32/255), so
  it is no ink at 16px though its outline is not empty.
- U+E007: a COLRv0 glyph whose layer is a box in a palette colour of alpha
  31/255, just under that least alpha (no ink); its own outline is a box.
- U+E008: the same box in a palette colour of alpha 32/255, the least
  alpha that counts (ink).
- space: empty.

"Rinch Ink Test Cbdt" (CBDT/CBLC; a bitmap glyph's outline is EMPTY unless
it says otherwise). Two 32-bit strikes of PNGs, at 16 and 64 ppem:

- U+E010: an opaque PNG in both strikes (ink).
- U+E011: an opaque PNG at 16 ppem, a fully transparent one at 64 (no ink at
  64; which strike a painter takes depends on the size it draws at).
- U+E012: a fully transparent PNG in both strikes (no ink).
- U+E018: a PNG of alpha 31/255 in both strikes, just under the least alpha
  that counts as ink (no ink).
- U+E019: a PNG of alpha 32/255 in both strikes, the least alpha that
  counts (ink).

an 8-bit strike at 20 ppem of bit-aligned masks (image format 2), a format
Vello draws in the text colour and swash's colour path rejects:

- U+E013: an opaque mask over an empty outline (Vello draws ink; the
  software painter falls back to the empty outline, no ink).
- U+E014: an opaque mask over a boxed outline (ink in both).
- U+E015: an all-zero mask over a boxed outline (Vello draws no ink).

and an 8-bit strike at 24 ppem of byte-aligned masks (image format 1),
which Vello does not draw at all ("unpacked mask data"):

- U+E016: an opaque mask over a boxed outline (Vello draws nothing; the
  software painter draws the box).

and a 32-bit strike that claims 0 ppem, the only strike holding its glyph:

- U+E017: an opaque PNG over a boxed outline. Vello takes the bitmap and
  scales it by `font_size / 0` (no ink it can be held to); the software
  painter skips a 0 ppem strike and draws the box.

"Rinch Ink Test Sbix" (sbix PNGs at 16 and 64 ppem; every outline empty):

- U+E020: an opaque PNG in both strikes (ink).
- U+E021: opaque at 16 ppem, fully transparent at 64 (no ink at 64).
- U+E022: fully transparent in both (no ink).
- U+E023: a `dupe` of U+E022's glyph in both strikes, over a BOXED outline.
  skrifa reads no bitmap for a `dupe`, so Vello draws the box (ink); swash
  follows the `dupe` to the transparent PNG and the software painter draws
  that (no ink).

"Rinch Ink Test Ccmp" (a glyph is a box unless it says otherwise):

- `a`, `e`, `f`, `i`: a box (ink).
- U+0301 COMBINING ACUTE ACCENT: a box (an inked mark), zero advance.
- `ablank`: an EMPTY glyph with an advance, mapped from no character. The
  `ccmp` feature substitutes it for `a` before U+0301, so `a` + U+0301 draws
  only the accent though `a`'s own cmap glyph is a box; `e` + U+0301 draws
  both.
- `f_i`: a box, the `liga` ligature of `f` and `i` (ink, as a real "fi"
  ligature draws both letters).

"Rinch Ink Test Vs" (a glyph is a box unless it says otherwise), a face that
blanks a base character with the very glyph a shaper hides a
default-ignorable with:

- `space`: EMPTY with a ZERO advance, so it is the glyph the shaper puts in
  place of a default-ignorable it hides, and nothing tells the two apart.
- `a`, `b`, `e`, `f`, `i`, `vs1` (U+FE00), `zwj` (U+200D), `wj` (U+2060),
  and U+05D0 HEBREW LETTER ALEF, for right-to-left text.
- U+0301 COMBINING ACUTE ACCENT: a box (an inked mark), zero advance.
- cmap14 maps `a` + U+FE00 to `space`: the selector blanks `a`. It maps
  `e` + U+FE00 to `evar`, a box (an ordinary inked variant).
- `ccmp` ligates `b` + U+200D into `space`: GSUB blanks `b`.
- `ccmp` swaps `c` before U+200D for `space`, then the U+200D after it for
  `zwjink`, a box: the joiner, substituted, is drawn and not hidden, and its
  ink is all that `c` + U+200D draws.
- `liga` ligates `f` + `i` into `f_i`, a box.
- The emoji ways of using them, every glyph a box: U+2764 + U+FE0F is
  `heartemoji` through cmap14; `ccmp` ligates U+1F468 U+200D U+1F469 into
  `family` and U+1F3F3 U+FE0F U+200D U+1F308 into `rainbowflag`, as an emoji
  face ligates a ZWJ sequence.

"Rinch Ink Test Script" (#3157; a glyph is a box unless it says otherwise), a
face whose lookups depend on the script it is shaped with:

- `space`: EMPTY with a ZERO advance, the glyph a hidden default-ignorable
  draws, as in "Rinch Ink Test Vs".
- `beh` (U+0628 ARABIC LETTER BEH), `one` (U+0031), `vs1` (U+FE00).
- `ccmp`, under the `arab` script only, swaps `one` for `onealt`, a box. Shaped
  as Arabic, a digit after Arabic letters draws `onealt`; shaped with a script
  guessed from the digit alone (none, so `DFLT`), it draws `one`.
"""

import os
import struct
import zlib

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import newTable
from fontTools.ttLib.tables import otTables as ot
from fontTools.ttLib.tables.BitmapGlyphMetrics import SmallGlyphMetrics
from fontTools.ttLib.tables.C_B_D_T_ import cbdt_bitmap_format_17
from fontTools.ttLib.tables.E_B_D_T_ import (
    ebdt_bitmap_format_1,
    ebdt_bitmap_format_2,
)
from fontTools.ttLib.tables.E_B_L_C_ import (
    SbitLineMetrics,
    Strike,
    eblc_index_sub_table_1,
)
from fontTools.ttLib.tables.sbixGlyph import Glyph as SbixGlyph
from fontTools.ttLib.tables.sbixStrike import Strike as SbixStrike


def box(pen):
    pen.moveTo((50, 0))
    pen.lineTo((50, 700))
    pen.lineTo((550, 700))
    pen.lineTo((550, 0))
    pen.closePath()


def huge_box(pen):
    pen.moveTo((0, 0))
    pen.lineTo((0, 3000))
    pen.lineTo((3000, 3000))
    pen.lineTo((3000, 0))
    pen.closePath()


def tiny_box(pen):
    pen.moveTo((100, 100))
    pen.lineTo((100, 120))
    pen.lineTo((120, 120))
    pen.lineTo((120, 100))
    pen.closePath()


def glyph(draw=None):
    pen = TTGlyphPen(None)
    if draw is not None:
        draw(pen)
    return pen.glyph()


def common_tables(fb, family, order, cmap, inked, metrics=None):
    """The tables every face shares: outlines (`inked` drawn as a box, the
    rest empty), metrics and names."""
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf({name: glyph(box if name in inked else None) for name in order})
    fb.setupHorizontalMetrics(metrics or {name: (600, 50) for name in order})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": family, "styleName": "Regular"})
    fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    fb.setupPost()
    # Fixed timestamps, so a rerun writes the same bytes.
    fb.updateHead(created=0, modified=0)
    fb.font.recalcTimestamp = False


def build(path, family, notdef_inked):
    order = [
        ".notdef", "space", "A", "B", "x", "acutecomb", "nullnotehead",
        "colorbox", "colorblank", "colorclear", "layerbox", "layerblank",
        "colrv1blank", "colrv1boxed", "colrhuge", "hugebox", "tinybox",
        "colorfaintest", "colorfaint",
    ]
    inked = {
        "A", "B", "colorbox", "colorblank", "colorclear", "layerbox",
        "colrv1boxed", "colorfaintest", "colorfaint",
    }
    if notdef_inked:
        inked.add(".notdef")
    metrics = {name: (600, 50) for name in order}
    metrics["acutecomb"] = (0, 0)
    fb = FontBuilder(1000, isTTF=True)
    common_tables(fb, family, order, {
        0x20: "space", 0x41: "A", 0x42: "B", 0x78: "x",
        0x301: "acutecomb", 0x1D159: "nullnotehead",
        0xE000: "colorbox", 0xE001: "colorblank", 0xE002: "colorclear",
        0xE003: "colrv1blank", 0xE004: "colrv1boxed", 0xE005: "colrhuge",
        0xE006: "tinybox", 0xE007: "colorfaintest", 0xE008: "colorfaint",
    }, inked, metrics)
    # `hugebox` replaces the box `common_tables` drew: a 3 em square.
    fb.font["glyf"]["hugebox"] = glyph(huge_box)
    fb.font["glyf"]["tinybox"] = glyph(tiny_box)
    fb.setupCPAL([[
        (1.0, 0.0, 0.0, 1.0),
        (0.0, 0.0, 0.0, 0.0),
        (1.0, 0.0, 0.0, 31 / 255),
        (1.0, 0.0, 0.0, 32 / 255),
    ]])
    opaque_box = {
        "Format": ot.PaintFormat.PaintGlyph,
        "Paint": {"Format": ot.PaintFormat.PaintSolid, "PaletteIndex": 0, "Alpha": 1.0},
        "Glyph": "layerbox",
    }
    fb.setupCOLR({
        "colorbox": [("layerbox", 0)],
        "colorblank": [("layerblank", 0)],
        "colorclear": [("layerbox", 1)],
        "colorfaintest": [("layerbox", 2)],
        "colorfaint": [("layerbox", 3)],
        "colrv1blank": opaque_box,
        "colrv1boxed": opaque_box,
        "colrhuge": dict(opaque_box, Glyph="hugebox"),
    })
    fb.save(path)


def png(size, alpha):
    """A square RGBA PNG of one colour: red at `alpha`."""
    row = b"\x00" + bytes([255, 0, 0, alpha]) * size

    def chunk(kind, data):
        crc = zlib.crc32(kind + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(row * size, 9))
        + chunk(b"IEND", b"")
    )


def line_metrics(ppem):
    m = SbitLineMetrics()
    m.ascender, m.descender, m.widthMax = ppem, 0, ppem
    m.caretSlopeNumerator, m.caretSlopeDenominator, m.caretOffset = 1, 0, 0
    m.minOriginSB, m.minAdvanceSB, m.maxBeforeBL, m.minAfterBL = 0, 0, 0, 0
    m.pad1, m.pad2 = 0, 0
    return m


def small_metrics(size):
    m = SmallGlyphMetrics()
    m.height, m.width, m.BearingX, m.BearingY, m.Advance = size, size, 0, size, size
    return m


def cbdt_strike(font, ppem, bit_depth, image_format, bitmaps):
    """One CBLC strike of `bitmaps` (glyph name to bitmap) in one index
    subtable of `image_format`, and its CBDT glyphs."""
    strike = Strike()
    size = strike.bitmapSizeTable
    size.colorRef = 0
    size.hori, size.vert = line_metrics(ppem), line_metrics(ppem)
    size.ppemX = size.ppemY = ppem
    size.bitDepth = bit_depth
    size.flags = 1
    sub = eblc_index_sub_table_1(None, font)
    sub.indexFormat, sub.imageFormat = 1, image_format
    sub.names = sorted(bitmaps, key=font.getGlyphID)
    strike.indexSubTables = [sub]
    return strike, bitmaps


def png_glyph(font, size, alpha):
    g = cbdt_bitmap_format_17(None, font)
    g.metrics, g.imageData = small_metrics(size), png(size, alpha)
    return g


def mask_glyph(font, size, value, bit_aligned=True):
    """An 8-bit mask, one byte a pixel: bit-aligned (format 2) or
    byte-aligned (format 1), the same bytes at this depth."""
    g = (ebdt_bitmap_format_2 if bit_aligned else ebdt_bitmap_format_1)(None, font)
    g.metrics, g.imageData = small_metrics(size), bytes([value]) * (size * size)
    return g


def build_cbdt(path):
    # Each strike's glyphs are a run of consecutive ids: an index subtable of
    # format 1 covers every id from its first to its last, so a gap would
    # give a glyph of another strike an entry in this one.
    order = [
        ".notdef", "space", "cbink", "cbhalf", "cbclear", "cbfaintest",
        "cbfaint", "cbmask", "cbmaskboxed", "cbmaskclear", "cbunpacked",
        "cbzero",
    ]
    fb = FontBuilder(1000, isTTF=True)
    common_tables(fb, "Rinch Ink Test Cbdt", order, {
        0x20: "space", 0xE010: "cbink", 0xE011: "cbhalf", 0xE012: "cbclear",
        0xE013: "cbmask", 0xE014: "cbmaskboxed", 0xE015: "cbmaskclear",
        0xE016: "cbunpacked", 0xE017: "cbzero", 0xE018: "cbfaintest",
        0xE019: "cbfaint",
    }, {"cbmaskboxed", "cbmaskclear", "cbunpacked", "cbzero"})
    font = fb.font
    strikes = [
        cbdt_strike(font, 16, 32, 17, {
            "cbink": png_glyph(font, 16, 255),
            "cbhalf": png_glyph(font, 16, 255),
            "cbclear": png_glyph(font, 16, 0),
            "cbfaintest": png_glyph(font, 16, 31),
            "cbfaint": png_glyph(font, 16, 32),
        }),
        cbdt_strike(font, 64, 32, 17, {
            "cbink": png_glyph(font, 64, 255),
            "cbhalf": png_glyph(font, 64, 0),
            "cbclear": png_glyph(font, 64, 0),
            "cbfaintest": png_glyph(font, 64, 31),
            "cbfaint": png_glyph(font, 64, 32),
        }),
        cbdt_strike(font, 20, 8, 2, {
            "cbmask": mask_glyph(font, 20, 255),
            "cbmaskboxed": mask_glyph(font, 20, 255),
            "cbmaskclear": mask_glyph(font, 20, 0),
        }),
        cbdt_strike(font, 24, 8, 1, {
            "cbunpacked": mask_glyph(font, 24, 255, bit_aligned=False),
        }),
        cbdt_strike(font, 0, 32, 17, {
            "cbzero": png_glyph(font, 16, 255),
        }),
    ]
    cblc, cbdt = newTable("CBLC"), newTable("CBDT")
    cblc.version = cbdt.version = 3.0
    cblc.strikes = [strike for strike, _ in strikes]
    cbdt.strikeData = [data for _, data in strikes]
    font["CBLC"], font["CBDT"] = cblc, cbdt
    fb.save(path)


def build_sbix(path):
    order = [".notdef", "space", "sbink", "sbhalf", "sbclear", "sbdupe"]
    fb = FontBuilder(1000, isTTF=True)
    common_tables(fb, "Rinch Ink Test Sbix", order, {
        0x20: "space", 0xE020: "sbink", 0xE021: "sbhalf", 0xE022: "sbclear",
        0xE023: "sbdupe",
    }, {"sbdupe"})
    sbix = newTable("sbix")
    for ppem, half_alpha in [(16, 255), (64, 0)]:
        strike = SbixStrike(ppem=ppem, resolution=72)
        for name, alpha in [("sbink", 255), ("sbhalf", half_alpha), ("sbclear", 0)]:
            strike.glyphs[name] = SbixGlyph(
                glyphName=name, graphicType="png ", imageData=png(ppem, alpha)
            )
        # A `dupe` names the glyph it repeats (its data is that glyph's id).
        strike.glyphs["sbdupe"] = SbixGlyph(
            glyphName="sbdupe", graphicType="dupe", referenceGlyphName="sbclear"
        )
        sbix.strikes[ppem] = strike
    fb.font["sbix"] = sbix
    fb.save(path)


def build_ccmp(path):
    order = [".notdef", "space", "a", "e", "f", "i", "acutecomb", "ablank", "f_i"]
    metrics = {name: (600, 50) for name in order}
    metrics["acutecomb"] = (0, 0)
    fb = FontBuilder(1000, isTTF=True)
    common_tables(fb, "Rinch Ink Test Ccmp", order, {
        0x20: "space", 0x61: "a", 0x65: "e", 0x66: "f", 0x69: "i",
        0x301: "acutecomb",
    }, {"a", "e", "f", "i", "acutecomb", "f_i"}, metrics)
    fb.addOpenTypeFeatures(
        "languagesystem DFLT dflt;\n"
        "languagesystem latn dflt;\n"
        "feature ccmp { sub a' acutecomb by ablank; } ccmp;\n"
        "feature liga { sub f i by f_i; } liga;\n"
    )
    fb.save(path)


def build_vs(path):
    order = [
        ".notdef", "space", "a", "b", "e", "f", "i", "acutecomb", "vs1",
        "zwj", "wj", "evar", "f_i", "vs16", "heart", "heartemoji", "man",
        "woman", "family", "flag", "rainbow", "rainbowflag", "alef",
        "c", "zwjink",
    ]
    cmap = {
        0x20: "space", 0x61: "a", 0x62: "b", 0x65: "e", 0x66: "f", 0x69: "i",
        0x301: "acutecomb", 0xFE00: "vs1", 0x200D: "zwj", 0x2060: "wj",
        0xFE0F: "vs16", 0x2764: "heart", 0x1F468: "man", 0x1F469: "woman",
        0x1F3F3: "flag", 0x1F308: "rainbow", 0x5D0: "alef",
        0x63: "c",
    }
    metrics = {name: (600, 50) for name in order}
    metrics["acutecomb"] = (0, 0)
    metrics["space"] = (0, 0)
    fb = FontBuilder(1000, isTTF=True)
    common_tables(fb, "Rinch Ink Test Vs", order, cmap,
                  set(order) - {".notdef", "space"}, metrics)
    fb.setupCharacterMap(cmap, uvs=[
        (0x61, 0xFE00, "space"),
        (0x65, 0xFE00, "evar"),
        (0x2764, 0xFE0F, "heartemoji"),
    ])
    fb.addOpenTypeFeatures(
        "languagesystem DFLT dflt;\n"
        "languagesystem latn dflt;\n"
        "lookup Ligatures {\n"
        "  sub b zwj by space;\n"
        "  sub man zwj woman by family;\n"
        "  sub flag vs16 zwj rainbow by rainbowflag;\n"
        "} Ligatures;\n"
        "lookup BlankC { sub c' zwj by space; } BlankC;\n"
        "lookup InkJoiner { sub space zwj' by zwjink; } InkJoiner;\n"
        "feature ccmp {\n"
        "  lookup Ligatures;\n"
        "  lookup BlankC;\n"
        "  lookup InkJoiner;\n"
        "} ccmp;\n"
        "feature liga { sub f i by f_i; } liga;\n"
    )
    fb.save(path)


def build_script(path):
    order = [".notdef", "space", "beh", "one", "onealt", "vs1"]
    cmap = {0x20: "space", 0x628: "beh", 0x31: "one", 0xFE00: "vs1"}
    metrics = {name: (600, 50) for name in order}
    metrics["space"] = (0, 0)
    fb = FontBuilder(1000, isTTF=True)
    common_tables(fb, "Rinch Ink Test Script", order, cmap,
                  set(order) - {".notdef", "space"}, metrics)
    fb.addOpenTypeFeatures(
        "languagesystem DFLT dflt;\n"
        "languagesystem arab dflt;\n"
        "feature ccmp {\n"
        "  script arab;\n"
        "  sub one by onealt;\n"
        "} ccmp;\n"
    )
    fb.save(path)


here = os.path.dirname(os.path.abspath(__file__))
build(os.path.join(here, "RinchInkTest.ttf"), "Rinch Ink Test", False)
build(os.path.join(here, "RinchInkTestBoxed.ttf"), "Rinch Ink Test Boxed", True)
build_cbdt(os.path.join(here, "RinchInkTestCbdt.ttf"))
build_sbix(os.path.join(here, "RinchInkTestSbix.ttf"))
build_ccmp(os.path.join(here, "RinchInkTestCcmp.ttf"))
build_vs(os.path.join(here, "RinchInkTestVs.ttf"))
build_script(os.path.join(here, "RinchInkTestScript.ttf"))
