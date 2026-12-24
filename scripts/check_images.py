#!/usr/bin/env python3
"""Compare native PNG, JPEG or SVG layout and RGB pixels with Typst, then time both CLIs."""
import argparse
import os
from pathlib import Path
import random
import statistics
import struct
import tempfile
import zlib

from compare_layout import fitz, lines
from hillclimb import run
from test_images import CLASS_ICON, STYLED_VECTOR, VECTOR, chunk, png


def pattern(w, h, alpha):
    """A deterministic RGB or RGBA gradient stored with PNG's Up filter."""
    channels = 4 if alpha else 3
    data = bytearray()
    previous = bytes(w)
    for y in range(h):
        row = bytearray(1 + channels * w)
        row[0] = 2
        if y == 0:
            row[1::channels] = bytes(x % 256 for x in range(w))
        else:
            row[2::channels] = bytes([13]) * w
        blue = bytes((x * y) % 255 for x in range(w))
        row[3::channels] = bytes((a - b) % 256 for a, b in zip(blue, previous))
        if alpha:
            row[4::4] = bytes([5]) * w
        previous = blue
        data.extend(row)
    return png(zlib.compress(data), w=w, h=h, color=6 if alpha else 2)


def fixtures(root, alpha=False):
    w, h = 2400, 800
    rng = random.Random(22458)
    noise = b"".join(b"\0" + rng.randbytes((4 if alpha else 3) * w) for _ in range(h))
    (root / "small.png").write_bytes(pattern(72, 36, alpha))
    (root / "large.png").write_bytes(pattern(w, h, alpha))
    (root / "noise.png").write_bytes(png(zlib.compress(noise), w=w, h=h, color=6 if alpha else 2))
    density = chunk(b"pHYs", struct.pack(">IIB", 5669, 5669, 1))
    gray = (b"\0" + bytes(range(256 if alpha else 128))) * 64
    (root / "gray.png").write_bytes(png(zlib.compress(gray), w=128, h=64, color=4 if alpha else 0, extra=density))
    yield "fit", ('#set image(width:56pt,height:45pt)\n'
                  '#image("small.png")\n#image("small.png",fit:"contain")\n'
                  '#pagebreak()\n#image("small.png",fit:"stretch")\n'
                  '#box(width:30pt,height:22pt,clip:true,stroke:2pt+red,image("small.png"))'), 4
    for name in ("small", "large", "noise"):
        yield name, f'Before#image("{name}.png")after.', 1
    yield "mixed", ('First page\n#align(center)[#image("small.png", width: 50%)]\n'
                    '#pagebreak()\nSecond page\n#image("gray.png")\n'
                    '#align(right)[#image("small.png", height: 20pt)]\nEnd.'), 3


def jpeg_fixtures(root, progressive=False):
    """Encode deterministic gradients and noise using the system JPEG encoder."""
    try:
        from PIL import Image, ImageFile
    except ImportError:
        raise SystemExit("JPEG comparisons require Pillow to generate test data") from None
    w, h = 2400, 800
    rng = random.Random(22458)
    if progressive:
        # libjpeg requires enough buffer to emit the whole scan in one go.
        ImageFile.MAXBLOCK = max(ImageFile.MAXBLOCK, 4 * w * h)
    for name, width, height, noise, subsampling in (
        ("small", 72, 36, False, 2), ("large", w, h, False, 2),
        ("noise", w, h, True, 2), ("detail", w, h, True, 0),
    ):
        if noise:
            sample = rng.randbytes(3 * width * height)
        else:
            sample = bytearray(3 * width * height)
            sample[::3] = bytes(x % 256 for x in range(width)) * height
            sample[1::3] = b"".join(bytes([y % 256]) * width for y in range(height))
            sample[2::3] = bytes((i // width + i % width) % 256 for i in range(width * height))
        image = Image.frombytes("RGB", (width, height), bytes(sample))
        image.save(root / f"{name}.jpg", quality=90, subsampling=subsampling, progressive=progressive)
        yield name, f'Before#image("{name}.jpg")after.', 1
    gray = Image.frombytes("L", (128, 64), bytes(range(128)) * 64)
    gray.save(root / "gray.jpg", quality=90, dpi=(144, 144), optimize=True, progressive=progressive)
    yield "mixed", ('First page\n#align(center)[#image("small.jpg", width: 50%)]\n'
                    '#pagebreak()\nSecond page\n#image("gray.jpg")\n'
                    '#align(right)[#image("small.jpg", height: 20pt)]\nEnd.'), 3


def svg_fixtures(root):
    """Check natural SVG size, scaled viewports, paths and repeated placements."""
    (root / "icon.svg").write_bytes(CLASS_ICON)
    yield "icon", '#box(baseline:-0.08em, image("icon.svg", height:1em, alt:"Diamond")) Here.', 2
    (root / "mark.svg").write_bytes(VECTOR)
    yield "mark", 'Before#image("mark.svg")after.', 4
    (root / "swatches.svg").write_bytes(STYLED_VECTOR)
    yield "swatches", 'Before#image("swatches.svg")after.', 4
    rects = "".join(
        f'<rect x="{5 + 10 * i}" y="{60 - i * 2}" width="8" height="{i * 2 + 10}" fill="#88a3bb"/>'
        for i in range(20)
    )
    points = " ".join(f"{5 + i / 4},{45 - i // 32 + i % 6}" for i in range(800))
    (root / "plot.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="90" viewBox="0 0 210 75">'
        f'{rects}<polyline points="{points}" fill="none" stroke="#123456"/></svg>', encoding="ascii"
    )
    yield "plot", 'Before#image("plot.svg", width: 90%)after.', 21
    yield "mixed", ('First page\n#align(center)[#image("mark.svg", width: 50%)]\n'
                    '#pagebreak()\nSecond page\n#image("plot.svg")\n'
                    '#align(right)[#image("mark.svg", height: 20pt)]\nEnd.'), 29


def compare(native, reference, expected, vectors=False):
    worst = 0.0
    count = changed = channels = 0
    with fitz.open(native) as actual, fitz.open(reference) as oracle:
        if actual.is_repaired or len(actual) != len(oracle):
            raise SystemExit(f"{native.stem} invalid PDF or page count")
        for a, b in zip(actual, oracle):
            label = f"{native.stem} page {a.number + 1}"
            rows, truth = lines(a), lines(b)
            images, expected_images = a.get_image_info(xrefs=True), b.get_image_info(xrefs=True)
            if a.rect != b.rect or len(rows) != len(truth) or len(images) != len(expected_images):
                raise SystemExit(f"{label} page size, line count or image count differs")
            for x, y in zip(rows, truth):
                if x.text != y.text:
                    raise SystemExit(f"{label} text differs")
                worst = max(worst, abs(x.x - y.x), abs(x.y - y.y))
            masks = {xref: mask for xref, mask, *_ in a.get_images()}
            expected_masks = {xref: mask for xref, mask, *_ in b.get_images()}
            for x, y in zip(images, expected_images):
                if any(x[k] != y[k] for k in ("width", "height", "colorspace", "bpc")):
                    raise SystemExit(f"{label} image dimensions, channel count or bit depth differ")
                if fitz.Pixmap(actual, x["xref"]).samples != fitz.Pixmap(oracle, y["xref"]).samples:
                    raise SystemExit(f"{label} decoded image samples differ")
                mask, expected_mask = masks[x["xref"]], expected_masks[y["xref"]]
                if bool(mask) != bool(expected_mask) or (mask and
                        fitz.Pixmap(actual, mask).samples != fitz.Pixmap(oracle, expected_mask).samples):
                    raise SystemExit(f"{label} decoded alpha samples differ")
                count += 1
                worst = max(worst, *(abs(i - j) for i, j in zip(x["bbox"], y["bbox"])))
            if vectors:
                shapes, expected_shapes = a.get_drawings(), b.get_drawings()
                if len(shapes) != len(expected_shapes):
                    raise SystemExit(f"{label} number of drawings differs")
                for x, y in zip(shapes, expected_shapes):
                    if x["type"] != y["type"]:
                        raise SystemExit(f"{label} drawing fill or stroke differs")
                    count += 1
                    worst = max(worst, *(abs(i - j) for i, j in zip(x["rect"], y["rect"])))
            if worst > 0.01:
                raise SystemExit(f"{label} geometry differs by {worst:.4f} pt")
            # The same samples in DeviceRGB vs ICC sRGB can round a level apart.
            left, right = a.get_pixmap(dpi=144).samples, b.get_pixmap(dpi=144).samples
            channels += len(left)
            for x, y in zip(left, right, strict=True):
                if abs(x - y) > 1:
                    raise SystemExit(f"{label} RGB render differs by more than 1/255 at 144 dpi")
                changed += x != y
    unit = "vector shapes" if vectors else "image placements"
    if count != expected:
        raise SystemExit(f"expected {expected} {unit}, got {count}")
    return worst, changed, channels


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default=os.environ.get("TYPRST_BIN", "./typrst"))
    parser.add_argument("--typst", default=os.environ.get("TYPRST_TYPST", "typst"))
    parser.add_argument("--runs", type=int, default=7, help="timed runs per CLI, 0 to compare only")
    formats = parser.add_mutually_exclusive_group()
    formats.add_argument("--alpha", action="store_true", help="check PNG samples with an alpha channel")
    formats.add_argument("--jpeg", action="store_true", help="generate baseline JPEG samples using Pillow")
    formats.add_argument("--progressive", action="store_true", help="generate progressive JPEG samples using Pillow")
    formats.add_argument("--svg", action="store_true", help="check SVG paths and drawing bounds")
    args = parser.parse_args()
    if args.runs < 0:
        parser.error("--runs must be nonnegative")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"), TYPST_IGNORE_SYSTEM_FONTS="true",
                   SOURCE_DATE_EPOCH="1700000000")
        for key in ("TYPST_FONT_PATHS", "TYPRST_FONT_PATHS", "TYPST_IGNORE_EMBEDDED_FONTS",
                    "TYPST_ROOT", "TYPST_FEATURES"):
            env.pop(key, None)
        if args.svg:
            cases = svg_fixtures(root)
        elif args.jpeg or args.progressive:
            cases = jpeg_fixtures(root, args.progressive)
        else:
            cases = fixtures(root, args.alpha)
        unit = "shape(s)" if args.svg else "placement(s)"
        for name, body, count in cases:
            src, pdf, ref = root / f"{name}.typ", root / f"{name}.pdf", root / "reference.pdf"
            src.write_text('#set page(width:260pt, height:190pt, margin:12pt)\n' + body + '\n', encoding="utf-8")
            commands = ([args.binary, "build", src, "--engine", "native", "-o", pdf],
                        [args.typst, "compile", "--ignore-system-fonts", src, ref])
            for cmd in commands:
                run(cmd, env)
            error, changed, channels = compare(pdf, ref, count, args.svg)
            print(f"{name:6}  {count} {unit}  max delta {error:.5f} pt"
                  f"  {changed}/{channels} RGB channels off by 1", end="")
            if args.runs:
                samples = ([], [])
                for i in range(args.runs):
                    for j in (i % 2, 1 - i % 2):
                        samples[j].append(run(commands[j], env)[0] / 1e6)
                native, typst = map(statistics.median, samples)
                print(f"  native {native:.2f} ms  Typst {typst:.2f} ms  {typst / native:.2f}x", end="")
            print(flush=True)


if __name__ == "__main__":
    main()
