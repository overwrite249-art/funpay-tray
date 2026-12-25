"""Rebuilds assets/Inter-*.ttf from the original variable font (needs fonttools).

    curl -Lo Inter.ttf "https://raw.githubusercontent.com/google/fonts/main/ofl/inter/Inter%5Bopsz,wght%5D.ttf"
    python tools/make_fonts.py Inter.ttf assets

Keeps Latin, Russian and Ukrainian letters and the currency signs, which makes
each file about 30 KB instead of 860 KB. Other characters come from fallbacks.
"""
import sys

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

CHARS = (
    [*range(0x20, 0x7F), 0xA0, 0xA7, 0xA9, 0xAB, 0xB0, 0xB1, 0xB7, 0xBB, 0xD7]
    + [0x401, 0x404, 0x406, 0x407, 0x40E, *range(0x410, 0x450), 0x451, 0x454, 0x456, 0x457, 0x45E, 0x490, 0x491]
    + [0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x201E, 0x2022, 0x2026]
    + [0x20AC, 0x20B4, 0x20BD, 0x20B8, 0x2116, 0x2212]
)


def make(source, target, weight):
    font = instancer.instantiateVariableFont(TTFont(source), {"wght": weight, "opsz": 14})
    options = subset.Options()
    options.layout_features = ["kern"]
    options.hinting = False
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]
    options.notdef_outline = True
    job = subset.Subsetter(options)
    job.populate(unicodes=CHARS)
    job.subset(font)
    font.save(target)


if __name__ == "__main__":
    source, folder = sys.argv[1:3]
    make(source, f"{folder}/Inter-Regular.ttf", 420)
    make(source, f"{folder}/Inter-Bold.ttf", 700)
