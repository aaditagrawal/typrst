#!/usr/bin/env python3
"""Build supplementary encodings and styles for Libertinus Serif."""
import argparse
import contextlib
import io
from pathlib import Path

from generate_assets import (FACES, ROOT, SPECIAL, TTFont, array, charset, cmap,
                             compress_metrics, face, literal, string)


def encoding(cyrillic):
    # ASCII, common punctuation and the 15 alternate glyphs retain their
    # existing values. Reserve 173 for the per-encoding assignment below.
    chars = " «»–—“”„‘’‚…−′″•€‹›°·×" + ("²±" if cyrillic else "")
    if cyrillic:
        chars += "".join(chr(i) for i in range(0x400, 0x460))
        chars += "Ґґ№ҒғҚқҢңҮүҰұҺһӘәӨө§ҖҗҲҳ"
    else:
        lower = "āăąćčďđēėęěğģħīįķĺļľłńņňőŕřśşšťūůűųźżžșțċġĩǒịáâäçéëíîóôöúüýñ"
        chars += lower + lower.upper() + "ıİ"
    result = {i: c for i, c in charset().items() if i <= 18 or 32 <= i <= 126 or c in chars}
    free = iter(i for i in range(1, 256) if i != 173 and i not in result)
    for c in chars:
        if c not in result.values():
            result[next(free)] = c
    # Justified text uses only the primary encoding. In the additional
    # Latin encoding 173 can therefore stand for a narrow no-break space,
    # and in Cyrillic for the second-level list marker.
    if not cyrillic:
        result[173] = "\u202f"
    else:
        result[173] = "‣"
    # The supplementary banks each have a free code at zero. Only a
    # matched input space may use it, never an unknown scalar.
    result[0] = "\u200a" if cyrillic else "\u2009"
    return dict(sorted(result.items()))


def symbol_encoding():
    # Preserve the main ASCII and common punctuation positions for mixed
    # words. Use the remaining slots for monotonic Greek, common polytonic
    # forms, arrows, geometric marks and scientific notation in prose.
    greek = "Ά·ΈΉΊΌΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώϑϕϰ"
    accents = "ἃἔἰἴἶὅὐὲὴῦῳῷ"
    punctuation = " «»–—“”„‘’‚…−′″•€‹›°·×²±"
    marks = "◆◇□■●○▲△▼▽★♥♦♣♠↑↓→←↔⇒⇐⇔≈≤≥‖√∏∑∫∞∪∩∗"
    chars = punctuation + greek + accents + marks
    result = {i: c for i, c in charset().items() if i <= 18 or 32 <= i <= 126 or c in chars}
    free = iter(i for i in range(1, 256) if i not in result and i != 173)
    for c in chars:
        if c not in result.values():
            result[next(free)] = c
    # In the symbol bank a literal soft hyphen never shares this slot.
    result[0] = "\u2002"
    result[173] = "≱"
    return dict(sorted(result.items()))


def encode_table(name, mapping):
    data = cmap(mapping, "Typrst-" + name)
    print(f"const {name}_CMAP: [u8; {len(data)}] = {literal(data)}")
    print(f"fn {name.lower()}_glyph(code: u8) -> str {{\n    match code {{")
    for i, s in mapping.items():
        if i < 32 or i > 126:
            print(f"        {i} => {string(s)},")
    print('        _ => "",\n    }\n}\n')
    # Directly index frequent Latin or Cyrillic code points. The
    # remaining sparse punctuation and accents use the small match.
    limit = {"CYRILLIC": 0x500, "SYMBOL": 0x400, "CENTRAL": 0x220}[name]
    codes = [0] * limit
    for i, s in mapping.items():
        if i >= 16 and not 32 <= i <= 126 and ord(s) < limit:
            codes[ord(s)] = i
    array(name + "_CODES", "u8", codes)
    print(f"@inline(always)\nfn {name.lower()}_code(scalar: u32) -> u8 {{")
    print(f"    if scalar < {limit} {{ return {name}_CODES[scalar.to_u64()] }}")
    print("    match scalar {")
    for i, s in mapping.items():
        if i >= 16 and not 32 <= i <= 126 and ord(s) >= limit:
            print(f"        0x{ord(s):04x} => {i},")
    print("        _ => 0,\n    }\n}\n")


def latin_lookup(font, tag):
    gsub = font["GSUB"].table
    latin = next(s.Script for s in gsub.ScriptList.ScriptRecord if s.ScriptTag == "latn")
    result = {}
    for i in latin.DefaultLangSys.FeatureIndex:
        record = gsub.FeatureList.FeatureRecord[i]
        if record.FeatureTag != tag:
            continue
        for index in record.Feature.LookupListIndex:
            item = gsub.LookupList.Lookup[index]
            assert item.LookupType in (1, 2)
            for table in item.SubTable:
                for name, glyph in table.mapping.items():
                    if isinstance(glyph, list) and len(glyph) == 1:
                        glyph, = glyph
                    result[name] = glyph
    assert result
    return result


def caps_font(path, tags):
    """Share one encoding across regular, bold, italic and bold italic."""
    font = TTFont(path)
    available = font.getBestCmap()
    small = latin_lookup(font, "smcp")
    capitals = latin_lookup(font, "c2sc")
    # Lowercase glyphs always use their small-cap form. Reuse the primary
    # byte assignments and allocate extra slots for the all-cap variants.
    source = {i: c for i, c in charset().items() if 32 <= i <= 126 or i >= 192
              or c in "‘’“”«»–—…·°ŒŠŽœšžŸ¡¿"}
    primary = {c: i for i, c in charset().items()}
    source.update({0: chr(160), 13: "Q", 14: "q", 15: "Q"})
    glyphs = {0: available[160], 13: "Q.u", 14: "q.sc.u", 15: "q.sc.u"}
    slots = iter(i for i in range(256) if i not in source)
    all_caps = list(range(256))
    for i, c in list(source.items()):
        if i < 16:
            continue
        raw = available[ord(c)]
        glyphs[i] = small.get(raw, raw)
        replacement = capitals.get(raw, glyphs[i])
        if replacement != glyphs[i]:
            j = next(slots)
            source[j], glyphs[j], all_caps[i] = c, replacement, j
    assert all(isinstance(glyph, str) for glyph in glyphs.values())
    original = charset()
    codes = [i if i in source and source[i] == original.get(i) else 0 for i in range(256)]
    codes[:32] = [0] * 32
    codes += [all_caps[i] if codes[i] else 0 for i in range(256)]
    entry = face(path, tags, scripts=("latn",), substitutions=glyphs)
    assert entry[0][0] == entry[0][32]
    for space in [0, 32]:
        assert all(row[space] == 0 for row in entry[1]) and not any(entry[1][space])
    return entry, (source, codes, [primary[source.get(i, " ")] for i in range(256)])


def alternate_font(path, tags):
    """Pack subscripts, superscripts and slashed zero in one encoding."""
    font = TTFont(path)
    cmap_table = font.getBestCmap()
    glyphs = {i: cmap_table[i] for i in range(32, 127)}
    source = {i: chr(i) for i in glyphs}
    # Preserve the primary ASCII and ligature assignments for slashed zero.
    for i in range(1, 16):
        source[i], glyphs[i] = SPECIAL[i]
    spare = iter([*range(127, 256), *range(16, 32)])
    encoded = {}

    def code(char, glyph):
        key = (char, glyph)
        if key not in encoded:
            i = next(spare)
            glyphs[i] = glyph
            source[i] = char
            encoded[key] = i
        return encoded[key]

    forms = []
    for tag in ("subs", "sups", "zero"):
        lookup = latin_lookup(font, tag)
        row = [0] * 95
        for i in range(32, 127):
            if glyphs[i] in lookup:
                row[i - 32] = code(chr(i), lookup[glyphs[i]])
            elif tag == "zero":
                row[i - 32] = i
        forms.append(row)
    zero = forms.pop()
    assert [i for i, code in enumerate(zero, 32) if code != i] == [ord("0")]
    entry = face(path, tags, scripts=("latn",), substitutions=glyphs)
    assert all(row[32] == 0 for row in entry[1]) and not any(entry[1][32])
    os2 = font["OS/2"]
    italic = path.name in FACES[2:4]
    assert (os2.ySubscriptYSize, os2.ySubscriptYOffset) == (600, 75)
    assert (os2.ySuperscriptYSize, os2.ySuperscriptYOffset) == (600, 350)
    assert (os2.ySubscriptXOffset, os2.ySuperscriptXOffset) == ((-16, 74) if italic else (0, 0))
    return entry, (zero, forms, source)


def numeral_font(crate, tags):
    """A second alternate encoding for proportional figures and stylistic sets."""
    path = crate / "files" / "fonts" / FACES[0]
    font = TTFont(path)
    chars = charset()
    base = font.getBestCmap()
    # Keep WinAnsi positions for the directly supported text. The remaining
    # codes are substitutions, so their ToUnicode mappings use the source.
    keep = [*range(1, 19), *range(32, 127), *range(192, 256),
            133, 145, 146, 147, 148, 150, 151, 171, 187]
    glyphs = {i: SPECIAL[i][1] if i < 19 else base[ord(chars[i])] for i in keep}
    reverse = {i: i for i in keep}
    codes = {(i, name): i for i, name in glyphs.items()}
    free = iter(i for i in range(19, 256) if i != 173 and i not in glyphs)

    def assign(src, glyph):
        if (src, glyph) not in codes:
            slot = next(free)
            codes[src, glyph] = slot
            glyphs[slot] = glyph
            reverse[slot] = src
        return codes[src, glyph]

    gsub = font["GSUB"].table
    latin = next(s.Script for s in gsub.ScriptList.ScriptRecord if s.ScriptTag == "latn")
    features = {}
    for i in latin.DefaultLangSys.FeatureIndex:
        feature = gsub.FeatureList.FeatureRecord[i]
        tag = feature.FeatureTag
        if tag not in ("onum", "pnum", "salt") and not tag.startswith("ss"):
            continue
        values = features.setdefault(tag, {})
        for j in feature.Feature.LookupListIndex:
            lookup = gsub.LookupList.Lookup[j]
            for sub in lookup.SubTable:
                if lookup.LookupType == 1:
                    values.update(sub.mapping)
                else:
                    assert lookup.LookupType == 3 and tag == "salt"
                    assert set(sub.alternates) == {"germandbls"}
                    first, second = sub.alternates["germandbls"]
                    values["germandbls"] = first
                    print(f"const SECOND_SHARP_S: u8 = {assign(223, second)}")

    # The pinned GSUB applies onum before pnum. Follow the actual lookup
    # mapping for every digit. Eight keeps its tabular old-style glyph.
    figures = []
    for flags in range(4):
        for i in range(48, 58):
            name = glyphs[i]
            if flags & 1:
                name = features["onum"].get(name, name)
            if flags & 2:
                name = features["pnum"].get(name, name)
            figures.append(assign(i, name))
    array("FIGURE_CODES", "u8", figures)

    # The regular face uses its superior and inferior digits for frac.
    for label, text in [("TOP_DIGITS", "⁰¹²³⁴⁵⁶⁷⁸⁹"), ("LOW_DIGITS", "₀₁₂₃₄₅₆₇₈₉")]:
        array(label, "u8", [assign(i + 48, base[ord(c)]) for i, c in enumerate(text)])
    print(f"const FRACTION_SLASH: u8 = {assign(47, base[0x2044])}")

    # An affected character has just one replacement across the listed
    # features, except for the second salt choice of sharp S above.
    alternates = [0] * 256
    for bit, tag in enumerate(["salt"] + [f"ss{i:02d}" for i in range(1, 8)], 4):
        flag = 24 if tag == "salt" else 1 << bit
        for i in keep:
            name = features[tag].get(glyphs[i])
            if name is not None:
                slot = assign(i, name)
                assert alternates[i] & 255 in (0, slot)
                alternates[i] |= (flag << 8) | slot
    array("STYLE_CODES", "u32", alternates)
    array("FIGURE_TEXT", "u8", [reverse.get(i, 0) for i in range(256)])
    data = cmap({i: chars[src] for i, src in sorted(reverse.items())}, "Typrst-Figures")
    print(f"const FIGURE_CMAP: [u8; {len(data)}] = {literal(data)}")
    entry = face(path, tags, scripts=("latn",), substitutions=glyphs)
    assert all(row[32] == 0 for row in entry[1]) and not any(entry[1][32])
    return entry


def generate(crate):
    print("// Generated by scripts/generate_text.py from typst-assets 0.15.1.")
    print("// Libertinus Serif subsets. See NOTICE for licenses and copyrights.")
    print("namespace typrst\n")
    tags = set()
    fonts = []
    for name, cyrillic in [("CYRILLIC", True), ("CENTRAL", False)]:
        mapping = encoding(cyrillic)
        encode_table(name, mapping)
        if cyrillic:
            scripts = [0] * 256
            for i, s in mapping.items():
                if 0x0400 <= ord(s[0]) < 0x0500:
                    scripts[i] = 1
                elif s.isalpha():
                    scripts[i] = 2
            array("CYRILLIC_SCRIPT", "u8", scripts)
        scripts = ("latn", "cyrl") if cyrillic else ("latn",)
        for filename in FACES[:4]:
            entry = face(crate / "files" / "fonts" / filename, tags,
                         encoding=mapping, scripts=scripts)
            assert not any(entry[1][0]) and not any(row[0] for row in entry[1])
            if cyrillic:
                # Typst itemizes these as different scripts. A Cyrillic
                # lookup containing Latin 'x' cannot kern across that split.
                codes = {s: i for i, s in mapping.items()}
                for left in "УЎ":
                    entry[1][codes[left]][ord("x")] = 0
            fonts.append(entry)
    # These two faces retain the primary encoding and share its Unicode map.
    for suffix in ("Semibold", "SemiboldItalic"):
        path = crate / "files" / "fonts" / f"LibertinusSerif-{suffix}.otf"
        entry = face(path, tags)
        # Document.semibold_gap resolves the right-hand glyph before shaping.
        assert all(row[32] == 0 for row in entry[1])
        assert all(entry[1][32][i] == 0 for i in [*range(1, 16), ord("f"), ord("Q")])
        fonts.append(entry)
    alternate = []
    script_map = None
    for filename in FACES[:4]:
        entry, mapping = alternate_font(crate / "files" / "fonts" / filename, tags)
        assert script_map is None or mapping == script_map
        script_map = mapping
        alternate.append(entry)
    zero, forms, source = script_map
    print(f"const SLASHED_ZERO: u8 = {zero[ord('0') - 32]}")
    array("FORM_CODES", "u8", [i for row in forms for i in row])
    array("FORM_TEXT", "u8", [ord(source.get(i, " ")[-1]) for i in range(256)])
    assert all(char not in "&<>" or i == ord(char) for i, char in source.items())
    data = cmap(source, "Typrst-Forms")
    print(f"const FORM_CMAP: [u8; {len(data)}] = {literal(data)}")
    fonts.append(alternate[0])
    fonts.append(numeral_font(crate, tags))
    mapping = symbol_encoding()
    encode_table("SYMBOL", mapping)
    for name, table in (("PRIMARY", charset()), ("SYMBOL", mapping)):
        scripts = [0] * 256
        for i, s in table.items():
            if s.isalpha():
                scripts[i] = 1 if 0x386 <= ord(s[0]) < 0x400 or 0x1F00 <= ord(s[0]) < 0x2000 else 2
        array(name + "_SCRIPT", "u8", scripts)
    for filename in FACES[:4]:
        entry = face(crate / "files" / "fonts" / filename, tags, encoding=mapping)
        assert all(entry[0][i] != 0 for i in mapping)
        fonts.append(entry)
    caps = None
    for filename in FACES[:4]:
        entry, mapping = caps_font(crate / "files" / "fonts" / filename, tags)
        assert caps is None or mapping == caps
        caps = mapping
        fonts.append(entry)
    source, codes, text = caps
    array("CAPS_CODES", "u8", codes)
    array("CAPS_TEXT", "u8", text)
    data = cmap(source, "Typrst-Caps")
    print(f"const CAPS_CMAP: [u8; {len(data)}] = {literal(data)}")
    fonts.extend(alternate[1:])
    # The existing packed metrics leave six bits for kerning columns.
    # Compress primary and supplementary alphabets independently.
    for name, group in (("TEXT", fonts[:8]), ("SEMIBOLD", fonts[8:10]), ("FORM", alternate),
                        ("FIGURE", fonts[11:12]), ("SYMBOL", fonts[12:16]), ("CAPS", fonts[16:20])):
        metrics, kern = compress_metrics([f[0] for f in group], [f[1] for f in group])
        array(name + "_METRICS", "u32", metrics)
        array(name + "_KERN", "i16", kern)
    ids = [*range(56, 64), 64, 66, 65, 67, *range(92, 100), 101, 102, "_"]
    for name, index in (("text_spec", 2), ("text_descriptor", 3)):
        print(f"fn {name}(face: u8) -> str {{\n    match face {{")
        for i, entry in enumerate(fonts):
            print(f"        {ids[i]} => {string(entry[index])},")
        print("    }\n}\n")
    for i, entry in enumerate(fonts):
        print(f"const TEXT_FONT{i}: [u8; {len(entry[4])}] = {literal(entry[4])}")
    print("fn text_program(mut out: std.bytes.Bytes, face: u8) {\n    match face {")
    for i in range(len(fonts)):
        print(f"        {ids[i]} => out.push_bytes(TEXT_FONT{i}),")
    print("    }\n}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("crate", type=Path, help="directory containing typst-assets 0.15.1")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        generate(args.crate)
    dest = ROOT / "text_assets.blood"
    data = out.getvalue().encode()
    if args.check:
        if not dest.is_file() or dest.read_bytes() != data:
            raise SystemExit(f"stale generated file: {dest}")
    else:
        dest.write_bytes(data)


if __name__ == "__main__":
    main()
