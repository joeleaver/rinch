"""Build the `opsz` bench face of `text_opsz` (#3450).

    uv run --no-project --with fonttools==4.67.0 python -I make_inter_opsz.py

Writes `InterOpsz.ttf` next to this file: the bundled `Inter-Regular.ttf`
(rinch-dom's `assets/fonts`, OFL) subset to printable ASCII with every layout
feature kept, then made a variable face with one `opsz` axis, 14-32, default
14 (Inter 4's own range). The two masters differ only in their advances (the
32 master's are 4% narrower) and OS/2 x-height (1118 against 1080 units of
2048), so the face really varies, but its GSUB and GPOS are Inter's: what the
shaper builds a plan from costs what it does for a real text face.

No system font on the CI host has an `opsz` axis, and rinch bundles none, so
the bench carries its own. Inter is under the SIL Open Font License 1.1
(Copyright 2016 The Inter Project Authors), which the face's own name table
carries (IDs 13 and 14 are kept); it is renamed "Inter Opsz", as a modified
version.
"""

import os
import tempfile

from fontTools import subset, varLib
from fontTools.designspaceLib import AxisDescriptor, DesignSpaceDocument, SourceDescriptor
from fontTools.ttLib import TTFont

FAMILY = "Inter Opsz"


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    src = os.path.join(here, "../../rinch-dom/assets/fonts/Inter-Regular.ttf")
    options = subset.Options()
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    options.notdef_outline = True
    font = TTFont(src)
    sub = subset.Subsetter(options)
    sub.populate(unicodes=range(0x20, 0x7F))
    sub.subset(font)
    for record in font["name"].names:
        if record.nameID in (1, 16):
            record.string = FAMILY
    doc = DesignSpaceDocument()
    axis = AxisDescriptor()
    axis.tag, axis.name = "opsz", "Optical size"
    axis.minimum, axis.default, axis.maximum = 14, 14, 32
    doc.addAxis(axis)
    with tempfile.TemporaryDirectory() as tmp:
        small = os.path.join(tmp, "small.ttf")
        font.save(small)
        large_font = TTFont(small)
        hmtx = large_font["hmtx"].metrics
        for name, (adv, lsb) in hmtx.items():
            hmtx[name] = (round(adv * 0.96), lsb)
        large_font["OS/2"].sxHeight = 1080
        large = os.path.join(tmp, "large.ttf")
        large_font.save(large)
        for path, size in ((small, 14), (large, 32)):
            source = SourceDescriptor()
            source.path, source.location = path, {"Optical size": size}
            doc.addSource(source)
        var, _, _ = varLib.build(doc)
    var.save(os.path.join(here, "InterOpsz.ttf"))


if __name__ == "__main__":
    main()
