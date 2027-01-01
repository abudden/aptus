#!/usr/bin/env python3
"""Makes the condensed fonts in crates/aptus-win/fonts from the ordinary ones.

This only needs to be run if the ordinary fonts or the width below change,
because its results are kept in the repository.  It needs fontTools, for
example through Docker:

    docker run --rm -v "$PWD:/aptus" -w /aptus python:3 \\
        sh -c "pip install fonttools && python3 scripts/condense-fonts.py"

Every letter is made narrower by the same amount.  The instructions that fit
the letters to the pixels of the screen only move them up and down, so they
still work.
"""

from pathlib import Path

from fontTools.ttLib import TTFont

# The width of the new letters compared with the old.
WIDTH = 0.88
FAMILY = "Aptus Condensed"
FOLDER = Path(__file__).resolve().parent.parent / "crates" / "aptus-win" / "fonts"


def narrower(value):
    """Scales a horizontal distance, in the whole units that fonts use."""
    return round(value * WIDTH)


def condense(source, target, style):
    font = TTFont(source, recalcTimestamp=False)

    # The outlines.  A letter with an accent is made of other letters, which
    # are scaled by themselves, so only their positions are changed.
    shapes = font["glyf"]
    for name in font.getGlyphOrder():
        shape = shapes[name]
        if shape.isComposite():
            for part in shape.components:
                if hasattr(part, "x"):
                    part.x = narrower(part.x)
        elif shape.numberOfContours > 0:
            shape.coordinates.scale((WIDTH, 1.0))
            shape.coordinates.toInt()
    for name in font.getGlyphOrder():
        shapes[name].recalcBounds(shapes)

    # The space that each letter takes up.  The left edge has to match the
    # outline exactly.
    spacing = font["hmtx"].metrics
    for name, (advance, _) in list(spacing.items()):
        left = getattr(shapes[name], "xMin", 0)
        spacing[name] = (narrower(advance), left)
    font["OS/2"].xAvgCharWidth = narrower(font["OS/2"].xAvgCharWidth)
    # 3 is the standard's number for "condensed".
    font["OS/2"].usWidthClass = 3

    # Finer adjustments between letters, which Windows' basic text drawing does
    # not use, and a signature that no longer applies.
    for table in ("GPOS", "GSUB", "GDEF", "DSIG"):
        if table in font:
            del font[table]

    # A name of its own, so that it cannot be mistaken for the original.  The
    # copyright and licence stay.
    names = font["name"]
    values = {
        1: FAMILY,
        2: style,
        3: f"{FAMILY} {style}",
        4: f"{FAMILY} {style}",
        6: f"AptusCondensed-{style}",
        10: "Atkinson Hyperlegible, made narrower for Aptus Explorer.",
    }
    for record in list(names.names):
        if record.nameID in (16, 17, 18, 21, 22, 25):
            names.names.remove(record)
    for number, value in values.items():
        names.setName(value, number, 3, 1, 0x409)
        names.removeNames(nameID=number, platformID=1)
    font.save(target)
    print(f"Made {target.name}")


for style in ("Regular", "Bold"):
    condense(
        FOLDER / f"AtkinsonHyperlegible-{style}.ttf",
        FOLDER / f"AptusCondensed-{style}.ttf",
        style,
    )
