#!/usr/bin/env python3
"""Regenerate embedded fonts, ICC profiles, channel values and lorem prefix.

Run with Typst 0.15.1 on PATH and the extracted typst-assets 0.15.1 crate
as the argument. Pass --check to verify the files without modifying them.
For reproducible output use fontTools 4.61.1 and zlib 1.3.2. Neither Python
nor fontTools runs during a native build. See blood/NOTICE for the licenses.
"""
import argparse
import contextlib
import hashlib
import io
import json
import string as ascii_chars
import struct
import subprocess
import zlib
from pathlib import Path

from fontTools import subset
from fontTools.agl import UV2AGL
from fontTools.pens.boundsPen import ControlBoundsPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[1] / "blood"
FACES = ["LibertinusSerif-" + s + ".otf" for s in ("Regular", "Bold", "Italic", "BoldItalic")]
FACES += ["DejaVuSansMono" + s + ".ttf" for s in ("", "-Bold", "-Oblique", "-BoldOblique")]
# Use only the free byte codes. Keep the ASCII and WinAnsi fast paths intact.
EXTENDED = dict(zip([*range(19, 32), 127, 129, 141, 143, 144, 157],
                    "ɪəαβγδεθλμπσφωΔΩ→≤≥", strict=True))
# Extra single-byte glyphs. Keep these codes in sync with shape.blood.
EXTRAS = ["ff", "fi", "fl", "ft", "fh", "fj", "fk", "ffi", "ffl", "ffh", "ffj", "ffk"]
SPECIAL = {i + 1: (s, "_".join(s)) for i, s in enumerate(EXTRAS)}
SPECIAL.update({13: ("Q", "Q.u"), 14: ("f", "f.short"), 15: ("ff", "f_f.short"),
                16: ("−", "minus"), 17: ("′", "minute"), 18: ("″", "second")})


def literal(data):
    return 'b"' + "".join(chr(c) if 32 <= c < 127 and c not in (34, 36, 92)
                           else f"\\x{c:02x}" for c in data) + '"'


def string(data):
    return json.dumps(data, ensure_ascii=False).replace("$", "$$")


def charset():
    result = {i: s for i, (s, _) in SPECIAL.items()}
    for code in range(32, 256):
        if code == 127:
            continue
        char = bytes([code]).decode("cp1252", errors="ignore")
        if char:
            result[code] = char
    assert not EXTENDED.keys() & result.keys()
    result.update(EXTENDED)
    return result


def cmap(mapping=None, name="Typrst-UCS"):
    commands = [
        "/CIDInit /ProcSet findresource begin", "12 dict begin", "begincmap",
        "/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def",
        f"/CMapName /{name} def", "/CMapType 2 def",
        "1 begincodespacerange", "<00> <ff>", "endcodespacerange",
    ]
    mapping = [f"<{key:02x}> <{s.encode('utf-16be').hex()}>" for key, s in (mapping or charset()).items()]
    for i in range(0, len(mapping), 100):
        entries = mapping[i:i + 100]
        commands += [f"{len(entries)} beginbfchar", *entries, "endbfchar"]
    commands += ["endcmap", "CMapName currentdict /CMap defineresource pop", "end", "end", ""]
    return zlib.compress("\n".join(commands).encode(), 9)


def kern_table(font, names, scripts=("latn", "grek")):
    # Horizontal advances can be explicit pairs or class pairs.
    table = [[0] * 256 for _ in range(256)]
    if "CFF " not in font:
        return table
    gpos = font["GPOS"].table
    # The Greek lookups only add pairs of Greek glyphs to the
    # shared Latin lookups. Apply each lookup once across both scripts.
    lookups = set()
    for record in gpos.ScriptList.ScriptRecord:
        if record.ScriptTag in scripts:
            for index in record.Script.DefaultLangSys.FeatureIndex:
                feature = gpos.FeatureList.FeatureRecord[index]
                if feature.FeatureTag == "kern":
                    lookups.update(feature.Feature.LookupListIndex)
    for index in sorted(lookups):
        remaining = set(names)
        for sub in gpos.LookupList.Lookup[index].SubTable:
            assert sub.ValueFormat1 == 4 and sub.ValueFormat2 == 0
            if sub.Format == 1:
                # Libertinus Semibold Italic has one explicit-pair
                # subtable per lookup, with no later class fallback.
                assert len(gpos.LookupList.Lookup[index].SubTable) == 1
                codes = {name: code for code, name in names.items()}
                assert len(codes) == len(names)
                for first, pairs in zip(sub.Coverage.glyphs, sub.PairSet, strict=True):
                    if first not in codes:
                        continue
                    for pair in pairs.PairValueRecord:
                        if pair.SecondGlyph in codes:
                            table[codes[first]][codes[pair.SecondGlyph]] += pair.Value1.XAdvance
                continue
            assert sub.Format == 2
            for left, first in names.items():
                if left not in remaining or first not in sub.Coverage.glyphs:
                    continue
                remaining.remove(left)
                row = sub.Class1Record[sub.ClassDef1.classDefs.get(first, 0)].Class2Record
                for right, second in names.items():
                    table[left][right] += row[sub.ClassDef2.classDefs.get(second, 0)].Value1.XAdvance
    return table


def compress_metrics(all_widths, tables):
    # Intern equal columns across all faces, then equal rows. This packs
    # width and both kerning indices into a single lookup per glyph.
    columns = {}
    ids = []
    for i in range(256):
        key = tuple(row[i] for table in tables for row in table)
        ids.append(columns.setdefault(key, len(columns)))
    selected = [ids.index(i) for i in range(len(columns))]
    # A shaping run starts with a zero metric as its synthetic left
    # glyph. Keep row zero empty even if code zero has kerning pairs.
    assert all(row[0] == 0 for table in tables for row in table)
    rows = {(0,) * len(columns): 0}
    metrics = []
    for widths, table in zip(all_widths, tables):
        for i, row in enumerate(table):
            key = tuple(row[k] for k in selected)
            off = rows.setdefault(key, len(rows)) * len(columns)
            assert off < 16384 and ids[i] < 64 and widths[i] < 4096
            metrics.append((off << 18) | (ids[i] << 12) | widths[i])
    return metrics, [n for row in rows for n in row]


def ascii_pairs(metrics, kern):
    """Specialize common pairs for the default upright serif face.

    The low six bits uniquely identify ASCII letters. Retain the full
    incoming byte so any markup, ligature candidate or UTF-8 sequence
    immediately takes the general path. Row zero is a word boundary.
    """
    letters = [ord(c) for c in ascii_chars.ascii_letters]
    table = [0] * (64 * 256)
    for left in [0, *letters]:
        for right in letters:
            # Only a real substitution needs to return to the full
            # shaper. Ordinary f/Q pairs can use the same fast loop.
            if (left == ord("f") and chr(right) in "filthjkbTVWY") or (
                    left == ord("Q") and chr(right) in "uv"):
                continue
            key = ((left & 63) << 8) | right
            delta = kern[(metrics[left] >> 18) + ((metrics[right] >> 12) & 63)]
            width = (metrics[right] & 4095) + delta
            assert 0 < width < 65536 and not table[key]
            table[key] = ((delta & 65535) << 16) | width
    return table


def subset_tag(data):
    # ISO 32000-1 section 9.6.4 requires six uppercase letters and '+'.
    # Derive a stable tag from the actual subset, independent of compression.
    value = zlib.crc32(data)
    tag = ""
    for _ in range(6):
        value, digit = divmod(value, 26)
        tag += chr(ord("A") + digit)
    return tag


GREEK_NAMES = ("alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi "
               "omicron pi rho sigma tau upsilon phi chi psi omega").split()
GREEK = "αβγδεζηθικλμνξοπρστυφχψω"
MATH_SYMBOLS = "≠≤≥≈∈∉→⇒↔⇔≔⋅×÷±∞𝜕∇←∼≪≫"
MATH_FILE = "NewCMMath-Book.otf"


def math_chars():
    table = {ord(c): c for c in "0123456789!()+,.<=>[]"}
    table.update({42: "∗", 45: "−"})
    table.update(enumerate("′″‴⁗", 26))
    for i, c in enumerate(ascii_chars.ascii_uppercase + ascii_chars.ascii_lowercase):
        table[ord(c)] = "ℎ" if c == "h" else chr(0x1D434 + i)
    for i, c in enumerate(GREEK):
        table[128 + i] = chr(0x1D6FC + ord(c) - ord("α"))
        table[152 + i] = c.upper()
    table.update(enumerate(MATH_SYMBOLS, 176))
    table.update(enumerate(ascii_chars.ascii_lowercase, 200))
    for first in (226, 230, 234, 238, 14, 18, 22):
        table.update(enumerate("()[]", first))
    # Pre-built radical variants, followed by text/display operator pairs.
    table.update(enumerate("√√√√√√∑∑∏∏∫∫∮∮", 242))
    return table


# PDF simple fonts can address 256 glyphs. Each group uses the same
# encoding at text, script and scriptscript sizes. Leave control bytes
# and PDF string delimiters free in the additional encodings.
def symbol_banks():
    tables = [math_chars()]
    codes = {glyph: i for i, glyph in tables[0].items()}
    symbols = {}
    free = [i for i in range(33, 256) if i not in (40, 41, 92)]
    for line in Path(__file__).with_name("math-symbols.txt").read_text(encoding="utf-8").splitlines():
        if line.startswith("#") or not line:
            continue
        kind, scalar, glyph, *names = line.split()
        if glyph not in codes:
            if len(tables) == 1 or len(tables[-1]) == len(free):
                tables.append({})
            code = free[len(tables[-1])]
            tables[-1][code] = glyph
            codes[glyph] = (len(tables) - 1) * 768 + code
        if not scalar.isascii():
            names.append(scalar)
        for name in names:
            assert name not in symbols, name
            symbols[name] = (codes[glyph], ("atom", "binary", "relation", "comma").index(kind))
    return tables, symbols


BANKS, SYMBOLS = symbol_banks()
assert len(BANKS) == 4
FENCES = "⌊⌋⌈⌉{}|‖⟨⟩⟦⟧"
PIECES = {"(": "⎝⎜⎛", ")": "⎠⎟⎞", "[": "⎣⎢⎡", "]": "⎦⎥⎤",
          "{": "⎩⎪⎨⎧", "}": "⎭⎪⎬⎫",
          "|": "|||", "‖": "‖‖‖", "⟦": "⟦⟦⟦", "⟧": "⟧⟧⟧"}
LOW_PIECES = {"⌊": "⎣⎢⎢", "⌋": "⎦⎥⎥", "⌈": "⎢⎢⎡", "⌉": "⎥⎥⎤", "√": "√√√"}
# Plain strings in math use upright text, even in a script. The high
# half of this encoding carries delimiter variants and assembly parts.
aux = {ord(c): c for c in ascii_chars.ascii_letters + ascii_chars.digits + " .,-!?+:%="}
aux[127] = "−"  # Leading sign of interpolated negative numbers.
# Literal Unicode spaces in math are addressable glyphs. They differ
# from the invisible glue inserted by thin, med, thick, quad and wide.
aux.update(zip((34, 35, 36, 37, 38, 39, 47, 59, 60),
               "\u2002\u2003\u2007\u2008\u2009\u200a\u202f\u205f\u00a0"))
for i, char in enumerate(FENCES):
    aux.update(enumerate([char] * 8, 128 + 8 * i))
aux.update(enumerate("".join(PIECES.values()), 224))
aux.update(enumerate("".join(LOW_PIECES.values()), 16))
BANKS.append(aux)


def styled_char(c, style):
    """Math alphabet selection for Typst 0.15.1, including nested styles.

    Bits 0..1 select auto/upright/italic, bit 2 is bold, and bits 3..5
    select the family. The Unicode math alphabets have a few historical
    gaps filled by characters from the Letterlike Symbols block.
    """
    family, bold, slope = style >> 3, bool(style & 4), style & 3
    if c.isascii() and c.isdigit():
        start = {1: 0x1D7EC if bold else 0x1D7E2, 5: 0x1D7F6, 6: 0x1D7D8}
        return chr(start.get(family, 0x1D7CE if bold else 48) + int(c))
    if c in ascii_chars.ascii_letters:
        i = (ascii_chars.ascii_uppercase + ascii_chars.ascii_lowercase).index(c)
        italic = slope != 1
        if family == 1:
            return chr(0x1D5A0 + 52 * (2 * italic + bold) + i)
        if family in (2, 3):
            base = chr((0x1D4D0 if bold else 0x1D49C) + i)
            if not bold:
                base = dict(zip("BEFHILMRego", "ℬℰℱℋℐℒℳℛℯℊℴ")).get(c, base)
            return base + ("\ufe00" if family == 2 else "\ufe01")
        if family == 4:
            if bold:
                return chr(0x1D56C + i)
            return dict(zip("CHIRZ", "ℭℌℑℜℨ")).get(c, chr(0x1D504 + i))
        if family == 5:
            return chr(0x1D670 + i)
        if family == 6:
            if slope == 2 and c in "Ddeij":
                return chr(0x2145 + "Ddeij".index(c))
            return dict(zip("CHNPQRZ", "ℂℍℕℙℚℝℤ")).get(c, chr(0x1D538 + i))
        if bold:
            return chr((0x1D468 if italic else 0x1D400) + i)
        if italic:
            return "ℎ" if c == "h" else chr(0x1D434 + i)
        return c
    if c in "Ϝϝ":
        return chr(0x1D7CA + "Ϝϝ".index(c)) if bold else c
    if c == "ħ":
        return c if slope == 1 else "ℏ"
    if family == 6 and c in "ΓΠγπ":
        return dict(zip("ΓΠγπ", "ℾℿℽℼ"))[c]
    greek = "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡϴΣΤΥΦΧΨΩ∇αβγδεζηθικλμνξοπρςστυφχψω∂ϵϑϰϕϱϖ"
    i = greek.index(c)
    italic = slope == 2 or (slope == 0 and i >= 26)
    if family == 1:
        return chr((0x1D790 if italic else 0x1D756) + i)
    if bold:
        return chr((0x1D71C if italic else 0x1D6A8) + i)
    return chr(0x1D6E2 + i) if italic else c


CHANCERY = set()


def alphabets(font):
    # Use compact rows indexed by the normal glyph code. Alternate Greek
    # forms from the symbol dictionary occupy unused slots below ASCII.
    sources = {ord(c): c for c in ascii_chars.ascii_letters + ascii_chars.digits}
    sources.update(enumerate(GREEK + GREEK.upper(), 128))
    sources.update({192: "∂", 193: "∇"})
    extra = "Ϝϝϴςϵϑϰϕϱϖħ"
    sources.update(enumerate(extra, 1))
    print("fn math_alternate(code: u16) -> u64 {\n    match code {")
    for index, c in enumerate(extra, 1):
        print(f"        {SYMBOLS[c][0]} => {index},")
    print("        _ => 0,\n    }\n}\n")
    # Existing symbols keep their original bank, e.g. AA..ZZ. Reserve
    # the ASCII text and delimiter bank for non-mathematical shapes.
    codes = {s: i * 768 + j for i, bank in enumerate(BANKS[:4])
             for j, s in bank.items() if not (i == 0 and 200 <= j < 226)}
    free = [i for i in range(33, 256) if i not in (40, 41, 92)]
    available = font.getBestCmap()
    values = [0] * (64 * 194)
    for style in range(56):
        if style & 3 == 3:
            continue
        for code, c in sources.items():
            glyph = styled_char(c, style)
            if ord(glyph[0]) not in available:
                continue
            if glyph not in codes:
                if len(BANKS) == 5 or len(BANKS[-1]) == len(free):
                    BANKS.append({})
                slot = free[len(BANKS[-1])]
                BANKS[-1][slot] = glyph
                codes[glyph] = (len(BANKS) - 1) * 768 + slot
            values[style * 194 + code] = codes[glyph]
    # ss06 replaces the calligraphic capitals with chancery shapes.
    # Their search text still contains the original variation selector.
    # Family seven keeps a distinct code for each modified outline.
    extra = {}
    for style in range(56, 64):
        for code in sources:
            value = values[(style - 40) * 194 + code]
            if value and ord("A") <= code <= ord("Z"):
                if value not in extra:
                    assert len(BANKS[-1]) < len(free)
                    slot = free[len(BANKS[-1])]
                    bank = len(BANKS) - 1
                    BANKS[bank][slot] = BANKS[value // 768][value % 768]
                    CHANCERY.add((bank, slot))
                    extra[value] = bank * 768 + slot
                value = extra[value]
            values[style * 194 + code] = value
    array("MATH_ALPHABETS", "u16", values)


def symbol_index():
    # Pack the offset into the key buffer, class and glyph number. Keep
    # the bytes for a full comparison so arbitrary user names cannot alias.
    slots = [0] * 4096
    keys = bytearray()
    for name, (code, kind) in SYMBOLS.items():
        key = name.encode()
        index = 0
        for b in key:
            index = (31 * index + b) & 4095
        while slots[index]:
            index = (index + 1) & 4095
        assert len(keys) < 65536 and 0 < code < 8192 and len(key) < 256
        slots[index] = (len(keys) << 16) | (kind << 13) | code
        keys.append(len(key))
        keys.extend(key)
    array("SYMBOL_SLOTS", "u32", slots)
    print(f"const SYMBOL_NAMES: [u8; {len(keys)}] = {literal(keys)}")


MARKS = "".join(map(chr, (0x300, 0x301, 0x302, 0x303, 0x304, 0x305, 0x306, 0x307,
                           0x308, 0x20db, 0x20dc, 0x30a, 0x30b, 0x30c,
                           0x20d6, 0x20d7, 0x20e1, 0x20d0, 0x20d1))) + "⏟⏞⎵⎴⏝⏜⏡⏠"
MARK_BANK = 11
MARK_GLYPHS = [{}, {}]


def math_accents(font):
    """Two encodings for horizontal accents and stretchable operators."""
    cmap = font.getBestCmap()
    variants = font["MATH"].table.MathVariants
    assert variants.MinConnectorOverlap == 20
    constructions = dict(zip(variants.HorizGlyphCoverage.glyphs, variants.HorizGlyphConstruction))
    bank = len(BANKS)
    assert bank == MARK_BANK
    print(f"const MARK_BASE: u16 = {bank * 768}")
    print(f"const MARK_FACE: u8 = {44 + bank * 3}")
    slots = [iter(i for i in range(33, 256) if i not in (40, 41, 92)) for _ in MARK_GLYPHS]
    encodings = [{}, {}]

    def glyph(name, text, group=0):
        slot = next(slots[group])
        MARK_GLYPHS[group][slot] = name
        encodings[group][slot] = text
        return (bank + group) * 768 + slot

    # Each row starts with the ordinary glyph and holds up to eight
    # (code, advance) pairs plus a symmetric 3- or 5-part construction.
    rows = [0] * 26
    ends = []
    operators = {s: b * 768 + i for b, codes in enumerate(BANKS[:4]) for i, s in codes.items()
                 if len(s) == 1 and cmap[ord(s)] in constructions}
    print("fn stretch_row(code: u16) -> u64 {\n    match code {")
    for i, base in enumerate(operators.values(), 1 + len(MARKS)):
        print(f"        {base} => {i * 26},")
    print("        _ => 0,\n    }\n}\n")
    for text in MARKS + "".join(operators):
        group = int(text in operators)
        original = cmap[ord(text)]
        con = constructions.get(original)
        base = operators[text] if group else glyph(original, text)
        row = [base]
        if con:
            for item in con.MathGlyphVariantRecord:
                code = base if item.VariantGlyph == original else glyph(item.VariantGlyph, text, group)
                row.extend([code, item.AdvanceMeasurement])
        assert len(row) <= 17
        row += [0] * (17 - len(row))
        if con and con.GlyphAssembly:
            parts = con.GlyphAssembly.PartRecords
            assert len(parts) in (3, 5) and [p.PartFlags for p in parts] == [0, 1, 0, 1, 0][:len(parts)]
            left, ext, right = parts[0], parts[1], parts[-1]
            joint = left.EndConnectorLength
            assert joint == right.StartConnectorLength and joint >= 20
            assert ext.StartConnectorLength == ext.EndConnectorLength == ext.FullAdvance
            mid = None
            if len(parts) == 5:
                mid = parts[2]
                assert parts[3].glyph == ext.glyph
                assert joint == mid.StartConnectorLength == mid.EndConnectorLength
            for part in (left, ext, mid, right):
                row.extend([glyph(part.glyph, text, group), part.FullAdvance] if part else [0, 0])
            row.append(joint)
            ends.append((row[17], row[23], ord(text)))
        rows.extend(row + [0] * (26 - len(row)))
    array("MATH_MARKS", "u16", rows)
    # An assembled accent has one searchable character. Keep its first
    # and last glyph as run boundaries, even next to another accent.
    limits = [0] * 512
    print("fn Pdf.begin_mark(mut p: Pdf, first: u64) {\n    match first {")
    for left, right, char in ends:
        offset = (left // 768 - MARK_BANK) * 256
        limits[offset + left % 256] = 1
        limits[offset + right % 256] = 2
        print(f'        {offset + left % 256} => p.out.push_str("/Span<</ActualText<FEFF{char:04X}>>>BDC "),')
    print("        _ => {},\n    }\n}\n")
    array("MARK_EDGE", "u8", limits)

    # Preserve the original Unicode text when selecting a dotless outline.
    gsub = font["GSUB"].table
    dtls = next(f.Feature for f in gsub.FeatureList.FeatureRecord if f.FeatureTag == "dtls")
    substitutions = {k: v for i in dtls.LookupListIndex for st in gsub.LookupList.Lookup[i].SubTable
                     for k, v in st.mapping.items()}
    print("fn dotless_code(code: u16) -> u16 {\n    match code {")
    for b, table in enumerate(BANKS):
        for slot, name in math_glyphs(font, 0, b).items():
            if name in substitutions and b != 4 and not (b == 0 and 200 <= slot < 226):
                alt = glyph(substitutions[name], table[slot])
                print(f"        {b * 768 + slot} => {alt},")
    print("        _ => code,\n    }\n}\n")
    BANKS.extend(encodings)
    # SVG has no syntax for selecting a specific OpenType MATH variant
    # or extender. Only keep the distinct outlines for this small bank.
    shapes = {}
    glyph_set = font.getGlyphSet()
    for group in range(len(MARK_GLYPHS)):
        for level in range(3):
            for slot, name in math_glyphs(font, level, MARK_BANK + group).items():
                shapes.setdefault(name, []).append(str(group * 768 + level * 256 + slot))
    print("fn math_mark_path(slot: u16) -> str {\n    match slot {")
    for name, slots in shapes.items():
        pen = SVGPathPen(glyph_set)
        glyph_set[name].draw(pen)
        print(f"        {' | '.join(slots)} => {string(pen.getCommands())},")
    print('        _ => "",\n    }\n}\n')


def math_glyphs(font, script, bank=0):
    assert font["head"].unitsPerEm == 1000
    cmap = font.getBestCmap()
    names = {i: cmap[ord(c[0])] for i, c in BANKS[bank].items()}
    if bank >= MARK_BANK:
        names = MARK_GLYPHS[bank - MARK_BANK].copy()
    elif bank >= 5:
        selectors = next(t.uvsDict for t in font["cmap"].tables if t.format == 14)
        for code, glyph in BANKS[bank].items():
            if len(glyph) == 2:
                other = dict(selectors[ord(glyph[1])]).get(ord(glyph[0]))
                if other:
                    names[code] = other
    variants = font["MATH"].table.MathVariants
    if bank == 4:
        for i, char in enumerate(FENCES):
            index = variants.VertGlyphCoverage.glyphs.index(cmap[ord(char)])
            records = variants.VertGlyphConstruction[index].MathGlyphVariantRecord
            for j in range(8):
                names[128 + 8 * i + j] = records[j].VariantGlyph
        for char, components in (PIECES | LOW_PIECES).items():
            if char == "(":
                slot = 224
            elif char == "⌊":
                slot = 16
            index = variants.VertGlyphCoverage.glyphs.index(cmap[ord(char)])
            parts = variants.VertGlyphConstruction[index].GlyphAssembly.PartRecords
            if len(parts) == 5:  # a brace repeats the same extender twice
                assert parts[1].glyph == parts[3].glyph
                parts = [parts[0], parts[1], parts[2], parts[4]]
            if len(parts) == 2:
                # Mark the initial and final piece for PDF ActualText even
                # when one of them is an extender.
                parts = [parts[0], parts[0 if char in "⌈⌉" else 1], parts[1]]
            assert len(parts) == len(components)
            for part in parts:
                names[slot] = part.glyph
                slot += 1
    for i in [*range(14, 26), *range(226, 256)] if bank == 0 else ():
        index = variants.VertGlyphCoverage.glyphs.index(names[i])
        items = variants.VertGlyphConstruction[index].MathGlyphVariantRecord
        variant = (5 + (i - 14) // 4 if i < 26 else 1 + (i - 226) // 4 if i < 242
                   else i - 242 if i < 248 else i % 2)
        names[i] = items[variant].VariantGlyph
        if 242 <= i < 248:
            assert items[variant].AdvanceMeasurement == [1001, 1201, 1401, 1801, 2401, 3001][i - 242]
    # ss06 precedes ssty. For the historical Letterlike Symbols,
    # only the substituted chancery glyph has script alternates.
    if bank == MARK_BANK - 1:
        gsub = font["GSUB"].table
        feature = next(f.Feature for f in gsub.FeatureList.FeatureRecord if f.FeatureTag == "ss06")
        forms = {k: v for index in feature.LookupListIndex
                 for table in gsub.LookupList.Lookup[index].SubTable for k, v in table.mapping.items()}
        for code, name in names.items():
            if (bank, code) in CHANCERY:
                names[code] = forms[name]
    if script:
        gsub = font["GSUB"].table
        feature = next(f.Feature for f in gsub.FeatureList.FeatureRecord if f.FeatureTag == "ssty")
        # The second subtable holds the roundhand variation sequences.
        alternates = {}
        for index in feature.LookupListIndex:
            for table in gsub.LookupList.Lookup[index].SubTable:
                alternates.update(table.alternates)
        # Named operators are upright, ordinary text in the math font.
        # They shrink in scripts without changing glyph variants.
        for code, name in names.items():
            if bank == 4 or (bank == 0 and 200 <= code < 226):
                continue
            if variants := alternates.get(name):
                names[code] = variants[min(script, len(variants)) - 1]
    return names


def math_metrics(font):
    gs = font.getGlyphSet()
    info = font["MATH"].table.MathGlyphInfo
    ital = info.MathItalicsCorrectionInfo
    corrections = dict(zip(ital.Coverage.glyphs, [i.Value for i in ital.ItalicsCorrection]))
    k = info.MathKernInfo
    kerns = dict(zip(k.MathKernCoverage.glyphs, k.MathKernInfoRecords))
    acc = info.MathTopAccentAttachment
    attachments = {name: a.Value for name, a in zip(acc.TopAccentCoverage.glyphs, acc.TopAccentAttachment)}
    tables = [[0] * (768 * len(BANKS)) for _ in range(7)]
    # The typesetter measures CFF glyphs using the outline control box.
    # A named operator is shaped as upright text with no italic correction.
    for bank in range(len(BANKS)):
        for script in range(3):
            for code, name in math_glyphs(font, script, bank).items():
                pen = ControlBoundsPen(gs)
                gs[name].draw(pen)
                x0, y0, x1, y1 = pen.bounds or (0, 0, 0, 0)
                top = bottom = 0
                if name in kerns:
                    r = kerns[name]
                    assert r.TopLeftMathKern is None and r.BottomLeftMathKern is None
                    if r.TopRightMathKern:
                        assert r.TopRightMathKern.HeightCount == 0
                        top = r.TopRightMathKern.KernValue[0].Value
                    if r.BottomRightMathKern:
                        assert r.BottomRightMathKern.HeightCount == 0
                        bottom = r.BottomRightMathKern.KernValue[0].Value
                plain = bank == 4 or (bank == 0 and 200 <= code < 226)
                correction = 0 if plain else corrections.get(name, 0)
                # Large operators retain the correction for subscript offsets,
                # but do not include it in the advance of the operator itself.
                advance = font["hmtx"][name][0] + (correction if bank or code < 248 else 0)
                # Double the attachment to represent half-unit positions exactly.
                attach = 2 * attachments[name] if name in attachments else font["hmtx"][name][0] + correction
                for table, value in zip(tables, (advance, round(y1), round(-y0), correction, top, bottom, attach)):
                    table[bank * 768 + code + script * 256] = value
    return tables


def math_tables(path, regular):
    font = TTFont(path, recalcTimestamp=False)
    alphabets(font)
    math_accents(font)
    book = math_metrics(font)
    other = math_metrics(TTFont(regular, recalcTimestamp=False))
    print(f"const REGULAR_METRICS: u64 = {len(book[0])}")
    for name, values, second in zip(("ADVANCE", "TOP", "BOTTOM", "ITALIC", "SUP", "SUB", "ACCENT"), book, other):
        # Math accents are available in the default face only.
        array("MATH_" + name, "i16", values if name == "ACCENT" else values + second)
    print("fn math_text(code: u16) -> str {\n    match code {")
    for bank, glyphs in enumerate(BANKS):
        for i, text in glyphs.items():
            print(f"        {768 * bank + i} => {string(text)},")
    print('        _ => "",\n    }\n}\n')
    print("fn greek_code(name: str) -> u8 {\n    match name {")
    for i, key in enumerate(GREEK_NAMES):
        print(f'        "{key}" | "{GREEK[i]}" => {128 + i},')
        print(f'        "{key.capitalize()}" | "{GREEK[i].upper()}" => {152 + i},')
    print("        _ => 0,\n    }\n}\n")
    symbol_index()
    assert len(BANKS) <= 16
    print(f"const MATH_BANKS: u64 = {len(BANKS)}")
    for i, mapping in enumerate(BANKS):
        data = cmap(mapping, f"Typrst-Math{i}-UCS")
        print(f"const MATH_CMAP{i}: [u8; {len(data)}] = {literal(data)}")
    print("fn Pdf.math_map(mut p: Pdf, id: u64, bank: u64) {\n    match bank {")
    for i in range(len(BANKS)):
        print(f"        {i} => p.unicode_map(id, MATH_CMAP{i}),")
    print("        _ => {},\n    }\n}\n")


def pdf_float(number):
    """Shortest fixed-point spelling of these single-precision PDF values."""
    raw = struct.pack("!f", number)
    value, = struct.unpack("!f", raw)
    for places in range(10):
        text = f"{value:.{places}f}"
        if struct.pack("!f", float(text)) == raw:
            return text
    raise ValueError(f"cannot format PDF number {number}")


def face(path, tags, script=None, bank=0, encoding=None, scripts=("latn", "grek"),
         substitutions=None, fallback=False):
    font = TTFont(path, recalcTimestamp=False)
    otf = "CFF " in font
    units = font["head"].unitsPerEm
    ps = font["name"].getDebugName(6)
    cmap = font.getBestCmap()
    glyphs = {c: cmap[ord(s)] for c, s in (encoding or charset()).items()
              if (c == 0 or c >= 16) and ord(s) in cmap}
    if script is not None or (fallback and otf):
        family = "TyprstMath" if path.name == MATH_FILE else "TyprstMathRegular"
        if fallback:
            ps = family + "-Symbols"
        else:
            glyphs = math_glyphs(font, script, bank)
            ps = family + "-" + ("Text", "Script", "ScriptScript")[script] + (str(bank) if bank else "")
        cff = font["CFF "].cff
        cff.fontNames = [ps]
        top = cff.topDictIndex[0]
        top.FullName = ps
        top.FamilyName = family
        top.Notice = (f"Modified subset of {path.stem}, renamed and stripped for Typrst. "
                      "(C) 2019-2026 Antonis Tsolomitis. GUST Font License. See NOTICE.math.")
        del font["MATH"]
    elif substitutions is not None:
        glyphs = substitutions
    elif otf:
        glyphs.update({c: g for c, (_, g) in SPECIAL.items()})
    widths = [round(font["hmtx"][glyphs[i]][0] * 1000 / units) if i in glyphs else 0
              for i in range(256)]
    kern = kern_table(font, glyphs, scripts) if script is None and not fallback else []
    if otf and script is None and encoding is None and substitutions is None:
        # Typst draws an isolated ASCII hyphen at a discretionary break,
        # but extracts U+00AD. Reuse the outline after deriving kerning so
        # a duplicate name does not shadow the normal hyphen in GPOS.
        glyphs[173] = glyphs[ord("-")]
        widths[173] = widths[ord("-")]
        # Typst uses the normal space advance for a no-break space,
        # even in Semibold Italic where the font assigns a wider one.
        assert all(row[160] == 0 for row in kern) and not any(kern[160])
        widths[160] = widths[32]
    first = min(glyphs)
    chars = encoding if fallback else charset()
    differences = []
    prev = -2
    for i, name in sorted(glyphs.items()):
        if not otf:
            if i >= 32 and i not in EXTENDED and not fallback:
                continue
            # The TTF subset has no glyph names. Readers map these AGL
            # names via the Unicode cmap, including Greek Δ, Ω and μ.
            scalar = ord(chars[i])
            name = UV2AGL.get(scalar, f"uni{scalar:04X}")
        if prev + 1 != i:
            differences.append(str(i))
        differences.append("/" + name)
        prev = i
    base = "" if otf else "/BaseEncoding /WinAnsiEncoding "
    encoding = f"<< /Type /Encoding {base}/Differences [" + " ".join(differences) + "] >>"
    head = font["head"]
    bounds = " ".join(str(round(x * 1000 / units)) for x in
                      [head.xMin, head.yMin, head.xMax, head.yMax])
    angle = font["post"].italicAngle
    flags = 32 + (2 if otf else 1) + (64 if angle else 0)
    cap = getattr(font["OS/2"], "sCapHeight", units * 0.73)
    opts = subset.Options()
    opts.layout_features = []
    opts.hinting = False
    opts.drop_tables += ["FFTM", "PfEd"]
    sub = subset.Subsetter(options=opts)
    sub.populate(glyphs=list(glyphs.values()))
    sub.subset(font)
    if otf:
        data = font.getTableData("CFF ")
    else:
        # Preserve original bearings. Recomputing the glyph bounds from
        # quadratic control points shifts slanted Greek and IPA outlines.
        font.recalcBBoxes = False
        stream = io.BytesIO()
        font.save(stream)
        data = stream.getvalue()
    tag = subset_tag(data)
    if tag in tags:
        raise ValueError(f"duplicate PDF subset tag {tag} in {path.name}")
    tags.add(tag)
    ps = f"{tag}+{ps}"
    kind = "Type1" if otf else "TrueType"
    pdf_widths = widths[first:]
    if not otf:
        assert units == 2048 and all(font["hmtx"][g][0] == 1233 for g in glyphs.values())
        pdf_widths = ["602.05078125" if w else "0" for w in pdf_widths]
    spec = (f"<< /Type /Font /Subtype /{kind} /BaseFont /{ps} /Encoding {encoding}"
            f" /FirstChar {first} /LastChar 255 /Widths [{' '.join(map(str, pdf_widths))}]")
    ascent = round(font['hhea'].ascent * 1000 / units)
    descent = round(font['hhea'].descent * 1000 / units)
    cap_height = round(cap * 1000 / units)
    if not otf and not fallback:
        # Typst uses the typographic bounds for DejaVu Sans Mono. They
        # affect word grouping in text extractors, especially under rotation.
        os2 = font["OS/2"]
        ascent = pdf_float(os2.sTypoAscender * 1000 / units)
        descent = pdf_float(os2.sTypoDescender * 1000 / units)
        cap_height = pdf_float(getattr(os2, "sCapHeight", os2.sTypoAscender) * 1000 / units)
    desc = (f"<< /Type /FontDescriptor /FontName /{ps} /Flags {flags} /FontBBox [{bounds}]"
            f" /ItalicAngle {angle} /Ascent {ascent} /Descent {descent}"
            f" /CapHeight {cap_height} /StemV 80 /FontFile{3 if otf else 2} ")
    compressed = zlib.compress(data, 9)
    meta = "/Subtype /Type1C" if otf else f"/Length1 {len(data)}"
    header = f"<< {meta} /Filter /FlateDecode /Length {len(compressed)} >>\nstream\n"
    return widths, kern, spec, desc, header.encode() + compressed


def array(name, ty, values):
    print(f"const {name}: [{ty}; {len(values)}] = [")
    for i in range(0, len(values), 12):
        print("    " + ", ".join(map(str, values[i:i + 12])) + ",")
    print("]\n")


def colors(crate):
    for name, filename in (("GRAY_ICC", "sGrey-v4.icc"), ("RGB_ICC", "sRGB-v4.icc")):
        data = zlib.compress((crate / "files" / "icc" / filename).read_bytes(), 9)
        print(f"const {name}: [u8; {len(data)}] = {literal(data)}")

    # Match the shortest decimal spelling that reads back to the same
    # single-precision channel as an 8-bit Typst color. Keep the common
    # zero and one tokens in the same table, so lookup needs no branches.
    data = bytearray()
    offsets = [0]
    for level in range(256):
        data.extend(pdf_float(level / 255).encode("ascii"))
        offsets.append(len(data))
    print(f"const CHANNELS: [u8; {len(data)}] = {literal(data)}")
    array("CHANNEL_OFFSETS", "u16", offsets)

    # The preview conversion addresses the curves and the 6^4 CLUT at
    # known offsets in this exact CC0 profile. See blood/NOTICE.typst.
    profile = (crate / "files" / "icc" / "CMYK-to-XYZ.icc").read_bytes()
    expected = "73e1ba37d2bad5bab2a964f40a9eed96209666efc067c3322626214bbef234a0"
    if hashlib.sha256(profile).hexdigest() != expected:
        raise ValueError("unexpected CMYK profile")
    print(f"const CMYK_ICC: [u8; {len(profile)}] = {literal(profile)}")
    # moxcms 0.8.1 quantizes each sRGB corner through a 12-bit gamma
    # table before interpolating the final device color. The two
    # transfer segments meet at its continuous sRGB breakpoint.
    trc = bytearray()
    for i in range(4096):
        v = i / 4095
        corrected = v * 12.92 if v < 0.0030412825601275209 else (
            1.0550107189475866 * v ** (1 / 2.4) - 0.0550107189475866)
        scaled, = struct.unpack("!f", struct.pack("!f", corrected * 255))
        trc.append(int(scaled + 0.5))
    print(f"const CMYK_GAMMA: [u8; {len(trc)}] = {literal(trc)}")


def generate(crate):
    version = subprocess.check_output(["typst", "--version"], text=True)
    assert version.startswith("typst 0.15.1 ")
    print("// Generated by scripts/generate_assets.py from typst-assets 0.15.1.")
    print("// Font licenses and copyrights are in NOTICE. Do not edit by hand.")
    print("namespace typrst\n")
    colors(crate)
    tags = set()
    fonts = [face(crate / "files" / "fonts" / name, tags) for name in FACES]
    metrics, kern = compress_metrics([f[0] for f in fonts], [f[1] for f in fonts])
    array("METRICS", "u32", metrics)
    array("KERN", "i16", kern)
    array("ASCII_PAIRS", "u32", ascii_pairs(metrics, kern))
    print("// Modified NewCMMath subsets. See NOTICE.math for changes and license.")
    path = crate / "files" / "fonts" / MATH_FILE
    regular = path.with_name("NewCMMath-Regular.otf")
    math_tables(path, regular)
    fonts.extend(face(path, tags, script, bank) for bank in range(len(BANKS)) for script in range(3))
    fonts.extend(face(regular, tags, script, bank) for bank in range(5) for script in range(3))
    # User-selected faces use 8..31 and extra text faces use 56..67.
    ids = [*range(len(FACES)), *[32 + i if i < 24 else 44 + i
                                 for i in range(3 * len(BANKS))], *range(104, 118), "_"]
    for name, index in (("font_spec", 2), ("font_descriptor", 3)):
        print(f"fn {name}(face: u8) -> str {{\n    match face {{")
        for i, entry in enumerate(fonts):
            print(f"        {ids[i]} => {string(entry[index])},")
        print("    }\n}\n")
    for i, entry in enumerate(fonts):
        print(f"const FONT{i}: [u8; {len(entry[4])}] = {literal(entry[4])}")
    print("fn font_program(mut out: std.bytes.Bytes, face: u8) {\n    match face {")
    for i in range(len(fonts)):
        print(f"        {ids[i]} => out.push_bytes(FONT{i}),")
    print("    }\n}\n")
    data = cmap()
    print(f"const CMAP: [u8; {len(data)}] = {literal(data)}")
    print("fn glyph_string(code: u8) -> str {\n    match code {")
    for i, text in charset().items():
        if i < 32 or i > 126:
            print(f"        {i} => {string(text)},")
    print('        _ => "",\n    }\n}\n')
    print("fn extended_code(scalar: u32) -> u8 {\n    match scalar {")
    for code, ch in EXTENDED.items():
        print(f"        0x{ord(ch):04x} => {code},")
    print("        _ => 0,\n    }\n}\n")
    # Typst's deterministic generator yields a fixed prefix at every length,
    # except for the sentence-ending punctuation. Keep one extra word.
    text = json.loads(subprocess.check_output(["typst", "eval", "lorem(4097)"]))
    print(f"const LOREM: str = {string(text)}")
    # The high bits count spaces (including those around en dashes).
    # The low bits give the end byte in the immutable UTF-8 prefix.
    stops = []
    offset = 0
    for i, word in enumerate(text.split(" ")):
        offset += len(word.encode())
        assert offset < 65536
        if word != "–":
            stops.append((i << 16) | offset)
        offset += 1
    assert len(stops) == 4097
    array("LOREM_STOPS", "u32", stops[:-1])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("crate", type=Path, help="directory containing typst-assets 0.15.1")
    parser.add_argument("--check", action="store_true", help="report stale files without writing")
    args = parser.parse_args()
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        generate(args.crate)
    notice = (args.crate / "NOTICE").read_text(encoding="utf-8").splitlines(keepends=True)
    files = {
        ROOT / "assets.blood": out.getvalue().encode(),
        ROOT / "NOTICE": ("".join(notice[:326]) + """
US English hyphenation patterns in patterns.blood derived from hyph-en-us.tex.
Copyright (C) 1990, 2004, 2005 Gerard D.C. Kuiken
Copying and distribution of this file, with or without modification,
are permitted in any medium without royalty provided the copyright
notice and this notice are preserved.
""" + "".join(notice[327:449])).encode(),
    }
    if args.check:
        stale = [p.name for p, data in files.items() if not p.is_file() or p.read_bytes() != data]
        if stale:
            raise SystemExit("stale generated files: " + ", ".join(stale))
    else:
        for p, data in files.items():
            p.write_bytes(data)


if __name__ == "__main__":
    main()
