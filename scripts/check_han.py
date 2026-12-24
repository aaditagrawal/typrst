#!/usr/bin/env python3
"""Compare explicit Noto CJK paragraphs with Typst, including optional glyph outlines."""
import argparse
import io
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile
from time import perf_counter

from fontTools.cffLib import CFFFontSet
from fontTools.pens.recordingPen import RecordingPen
from fontTools.ttLib import TTFont

from check_math import differences, fitz


def outlines(pdf, original, sample):
    data = pdf.read_bytes()
    match = re.search(rb"/Length (\d+) /Subtype /CIDFontType0C >>\nstream\n", data)
    if not match:
        raise ValueError("missing CID font stream")
    cff = CFFFontSet()
    cff.decompile(io.BytesIO(data[match.end():match.end() + int(match[1])]), None)
    subset = cff.topDictIndex[0]
    cmap = original.getBestCmap()
    programs = original["CFF "].cff.topDictIndex[0].CharStrings
    if len(subset.charset) != len(set(sample)) + 1:
        raise ValueError("subset size differs from the number of unique glyphs")
    for c in sorted(set(sample)):
        left, right = RecordingPen(), RecordingPen()
        src, dst = programs[cmap[ord(c)]], subset.CharStrings[f"cid{ord(c):05d}"]
        src.draw(left)
        dst.draw(right)
        if (src.width, left.value) != (dst.width, right.value):
            raise ValueError(f"outline or advance mismatch for U+{ord(c):04X}")


def compile_pdf(command, env):
    start = perf_counter()
    result = subprocess.run(command, env=env, capture_output=True)
    if result.returncode or b"warning:" in result.stderr:
        raise RuntimeError(result.stderr.decode(errors="replace"))
    return 1000 * (perf_counter() - start)


def compare(args, folder, env, font, kind, weight, member, align, sample, label=""):
    src, ref, pdf = (folder / f"test.{ext}" for ext in ("typ", "ref.pdf", "pdf"))
    language = {
        "SC": 'lang: "zh"', "JP": 'lang: "ja"',
        "TC": 'lang: "zh", region: "TW"', "HK": 'lang: "zh", region: "HK"',
    }[member]
    family = f'"Noto {kind} CJK {member}"'
    if label == "paired":
        family = f'("Libertinus Serif", {family})'
    head = f'#set text(10pt, font: {family}, weight: "{weight.lower()}", {language})\n'
    if align:
        head += f"#set page(width: 113pt, height: 180pt, margin: 6pt)\n#set align({align})\n"
    src.write_text(head + sample, encoding="utf-8")
    reference = [args.typst, "compile", "--no-pdf-tags", "--ignore-system-fonts", src, ref]
    native = [args.binary, "build", src, "--engine", "native", "-o", pdf]
    compile_pdf(reference, env)
    compile_pdf(native, env)
    with fitz.open(ref) as a, fitz.open(pdf) as b:
        count, _, drift, error = differences(a, b, args.pixels)
        if label == "blocks" and a.get_toc() != b.get_toc():
            raise ValueError("bookmark hierarchy differs")
    if args.outlines and label != "blocks":
        used = "".join(c for c in sample if ord(c) >= 128 and c not in "μµ×") if label == "paired" else sample
        outlines(pdf, font, used)
    if label:
        label += " "
    result = f"{label}{member} {kind} {weight} {align or 'all'}  {count} glyphs  {drift:.5f} pt max"
    if args.pixels:
        result += f"  {error:.4%} ink error"
    if args.rounds:
        timings = {name: [] for name in ("typst", "native")}
        commands = [("typst", reference), ("native", native)]
        for _ in range(args.rounds):
            for name, command in commands:
                timings[name].append(compile_pdf(command, env))
            commands.reverse()
        result += "".join(f"  {name} {median(times):.2f} ms" for name, times in timings.items())
    print(result, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default=os.getenv("TYPRST_BIN", "./typrst"))
    parser.add_argument("--typst", default="typst")
    parser.add_argument("--font-dir", default=os.getenv("TYPRST_TEST_CJK_DIR", "/usr/share/fonts/opentype/noto"),
                        type=Path)
    parser.add_argument("--regional", action="store_true", help="include TC, HK and JP members")
    parser.add_argument("--mixed", action="store_true", help="also check mixed ASCII, digits and spaces")
    parser.add_argument("--paired", action="store_true", help="also pair Noto with Libertinus Serif")
    parser.add_argument("--blocks", action="store_true", help="also check headings, PDF bookmarks and lists")
    parser.add_argument("--all", action="store_true", help="also sweep U+4E00 to U+9FFF in each font")
    parser.add_argument("--outlines", action="store_true", help="compare paths and advance widths with fontTools")
    parser.add_argument("--pixels", action="store_true", help="compare 144 dpi grayscale rasters")
    parser.add_argument("--rounds", type=int, default=0, help="paired whole-process timing rounds after warmup")
    args = parser.parse_args()
    if args.rounds < 0:
        parser.error("--rounds must be non-negative")
    members = [("SC", 2)]
    if args.regional:
        members.extend((("TC", 3), ("HK", 4), ("JP", 0)))
    japanese = "日本語の文章を組版します。「東京の天気はどう？」今日は晴れです！パソコン・マウス、あて。"
    sample = "中文会自动换行。《图书》中的汉字（文字）可以分行。「今天天气好，明天也晴！」墫壿。"
    found = 0
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        env = dict(os.environ, TYPST_FONT_PATHS=str(args.font_dir.resolve()), TYPST_IGNORE_SYSTEM_FONTS="true",
                   XDG_CACHE_HOME=str(folder / "cache"), SOURCE_DATE_EPOCH="1700000000")
        for key in ("TYPRST_FONT_PATHS", "TYPST_IGNORE_EMBEDDED_FONTS"):
            env.pop(key, None)
        for kind in ("Sans", "Serif"):
            for weight in ("Regular", "Bold"):
                path = args.font_dir / f"Noto{kind}CJK-{weight}.ttc"
                if not path.is_file():
                    continue
                found += 1
                for member, index in members:
                    with TTFont(path, fontNumber=index, lazy=True) as font:
                        if font["name"].getDebugName(6) != f"Noto{kind}CJK{member.lower()}-{weight}":
                            parser.error(f"{path} requires the {member} face at index {index}")
                        short = japanese if member == "JP" else sample
                        for align in ("left", "center", "right"):
                            compare(args, folder, env, font, kind, weight, member, align, short * 5)
                            if args.mixed:
                                blend = "文 Typst 和PDF文字。2026年7月，中文ABC混排的AV字距。进度98.5%。粒径20µm，气温5.2℃。"
                                if member == "JP":
                                    blend = "サーバーAからサーバーBへ。日本語の学会論文Typstテンプレート。東京 2026 年。15.2%の改善。量子-古典、50-100μs、計算機×24。"
                                compare(args, folder, env, font, kind, weight, member, align, blend * 5, label="mixed")
                            if args.paired:
                                pair = "文 Typst 和PDF文字。office办公效率增加了15.2%。粒径20µm，进度35％。"
                                if member == "JP":
                                    pair = "サーバーAからサーバーBへ。文 Typst 語。office東京。量子-古典、50-100μs、計算機×24。"
                                compare(args, folder, env, font, kind, weight, member, align, pair * 5, label="paired")
                        if args.blocks:
                            title = "日本語とTypst" if member == "JP" else "中文和Typst"
                            blocks = '#set heading(numbering: "1.1")\n'
                            blocks += f"= {title}\n\n{short}\n\n== 文 ABC 字\n\n- 「{title}」\n- {short}\n\n"
                            blocks += "\n".join(f"+ {title}" for _ in range(11))
                            compare(args, folder, env, font, kind, weight, member, "left", blocks, label="blocks")
                        if args.all:
                            cmap = font.getBestCmap()
                            text = "".join(chr(i) for i in range(0x4E00, 0xA000) if i in cmap)
                            if member == "JP":
                                for lo, hi in ((0x3041, 0x3097), (0x309D, 0x30A0), (0x30A1, 0x3100)):
                                    text += "".join(chr(i) for i in range(lo, hi) if i in cmap)
                            compare(args, folder, env, font, kind, weight, member, None, text)
    if not found:
        parser.error("no Noto Sans or Serif CJK collection in --font-dir")


if __name__ == "__main__":
    main()
