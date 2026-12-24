#!/usr/bin/env python3
"""Portable native PNG, JPEG and SVG validation, PDF resource, preview and layout checks."""
import base64
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zlib

try:
    import fitz
except ImportError:
    fitz = None

BINARY = Path(os.environ.get("TYPRST_BIN", "./typrst")).resolve()
TYPST = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
MAGIC = b"\x89PNG\r\n\x1a\n"
RAW = b"\0" + bytes(range(24)) + (b"\x02" + bytes(range(24))) * 3
STREAM = zlib.compress(RAW)


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(stream=STREAM, w=8, h=4, depth=8, color=2, interlace=0, extra=b""):
    ihdr = struct.pack(">IIBBBBB", w, h, depth, color, 0, 0, interlace)
    return (MAGIC + chunk(b"IHDR", ihdr) + extra +
            chunk(b"IDAT", stream[:3]) + chunk(b"IDAT", stream[3:]) + chunk(b"IEND", b""))


def segment(kind, data):
    return b"\xff" + bytes([kind]) + struct.pack(">H", 2 + len(data)) + data


def jpeg(w=8, h=8, channels=1, sampling=0x11, dpi=72, dc=0, ac=0, length=1, stream=None, units=1):
    """Build a neutral-gray JFIF fixture with no encoder dependency."""
    ids = range(1, channels + 1)
    app = b"JFIF\0\x01\x01" + struct.pack(">BHH", units, dpi, dpi) + b"\0\0"
    quant = b"\0" + bytes([1]) * 64
    frame = struct.pack(">BHHB", 8, h, w, channels)
    frame += b"".join(bytes([i, sampling if i == 1 else 0x11, 0]) for i in ids)
    counts = bytes(length - 1) + b"\x01" + bytes(16 - length)
    tables = b"\0" + counts + bytes([dc]) + b"\x10" + counts + bytes([ac])
    scan = bytes([channels]) + b"".join(bytes([i, 0]) for i in ids) + b"\0\x3f\0"
    if stream is None:
        # Each block consists of a zero DC delta and an end-of-block symbol.
        x, y = sampling >> 4, sampling & 15
        units = ((w + 8*x - 1) // (8*x)) * ((h + 8*y - 1) // (8*y))
        bits = units * (x*y + channels - 1) * 2 * length
        stream = bytes(bits // 8) + (bytes([(1 << (-bits % 8)) - 1]) if bits % 8 else b"")
    return (b"\xff\xd8" + segment(0xe0, app) + segment(0xdb, quant) + segment(0xc0, frame) +
            segment(0xc4, tables) + segment(0xda, scan) + stream + b"\xff\xd9")


def grouped_ac(skip, count, eob=False):
    """1024² samples with short AC codes frequently ending near a block boundary."""
    code = (skip - 1) * 16 + 1
    # 0 for DC, 01 for a nonzero AC and optionally 10 for end of block.
    bits = "0" + "01" * count + "10" * eob
    stream = int(bits * 8, 2).to_bytes(len(bits), "big") * 2048
    data = jpeg(1024, 1024, ac=code, stream=stream)
    if eob:
        dc = b"\0\1" + bytes(16)
        ac = b"\x10\1\1" + bytes(14) + bytes([code, 0])
        data = data[:data.index(b"\xff\xc4")] + segment(0xc4, dc + ac) + data[data.index(b"\xff\xda"):]
    return data


def progressive():
    """16×8 grayscale with AC refinement, a redefined table and a two-block EOB run."""
    data = jpeg(w=16).replace(b"\xff\xc0", b"\xff\xc2")
    head = data[:data.index(b"\xff\xc4")]
    short = b"\x01" + bytes(15)
    dc = b"\x00" + short + b"\x00"
    ac = b"\x10\x01\x01" + bytes(14) + b"\x01\x00"
    # Each first AC block has one nonzero coefficient (01) and EOB (10).
    # The last scan skips two blocks with a single EOB run, refining both.
    return (head + segment(0xc4, dc) + segment(0xda, bytes([1, 1, 0, 0, 0, 0])) + b"\x3f" +
            segment(0xc4, ac) + segment(0xda, bytes([1, 1, 0, 1, 63, 1])) + b"\x66" +
            segment(0xc4, b"\x10" + short + b"\x10") +
            segment(0xda, bytes([1, 1, 0, 1, 63, 16])) + b"\x2f\xff\xd9")


def progressive_rgb(luma=0, chroma=0x11, omit=None):
    """One neutral RGB MCU with paired chroma tables for all scan types."""
    data = jpeg(channels=3).replace(b"\xff\xc0", b"\xff\xc2")
    head = data[:data.index(b"\xff\xc4")]
    tables = b"".join(bytes([table, 1]) + bytes(16) for table in (0, 1, 16, 17) if table != omit)
    dc = bytes([3, 1, luma, 2, chroma, 3, chroma, 0, 0])
    ac = b"".join(segment(0xda, bytes([1, channel, selector, 1, 63, 0])) + b"\x7f"
                  for channel, selector in ((1, luma), (2, chroma), (3, chroma)))
    return (head + segment(0xc4, tables) + segment(0xda, dc + b"\1") + b"\x1f" +
            ac + segment(0xda, dc + b"\x10") + b"\x1f\xff\xd9")


def restarted():
    """21 sequential MCUs, two per restart interval, wrapping RST7 back to RST0."""
    stream = b"".join(bytes([15, 255, 0xd0 + i % 8]) for i in range(10)) + b"\x3f"
    return jpeg(w=168, stream=stream).replace(b"\xff\xda", segment(0xdd, b"\0\2") + b"\xff\xda")


def exif(order=">", orientation=1, resolution=72):
    """Single IFD with orientation and square pixels at a declared dpi."""
    tiff = (b"II" if order == "<" else b"MM") + struct.pack(order + "HIH", 42, 8, 4)
    fields = (struct.pack(order + "HHIHH", 274, 3, 1, orientation, 0) +
              struct.pack(order + "HHII", 282, 5, 1, 62) +
              struct.pack(order + "HHII", 283, 5, 1, 70) +
              struct.pack(order + "HHIHH", 296, 3, 1, 2, 0))
    return segment(0xe1, b"Exif\0\0" + tiff + fields + bytes(4) +
                   struct.pack(order + "IIII", resolution, 1, resolution, 1))


def exif_pixels(order=">", width=8, height=8, color=1, short=False):
    """Single linked Exif IFD with sRGB and exact dimensions."""
    tiff = (b"II" if order == "<" else b"MM") + struct.pack(order + "HIH", 42, 8, 1)
    pointer = struct.pack(order + "HHII", 0x8769, 4, 1, 26) + bytes(4)
    fields = struct.pack(order + "HHHIHH", 3, 0xA001, 3, 1, color, 0)
    for tag, value in ((0xA002, width), (0xA003, height)):
        if short:
            fields += struct.pack(order + "HHIHH", tag, 3, 1, value, 0)
        else:
            fields += struct.pack(order + "HHII", tag, 4, 1, value)
    return segment(0xe1, b"Exif\0\0" + tiff + pointer + fields + bytes(4))


def empty_iptc(digest=True):
    data = b"Photoshop 3.0\0" + b"8BIM" + struct.pack(">HHI", 0x0404, 0, 0)
    if digest:
        data += b"8BIM" + struct.pack(">HHI", 0x0425, 0, 16) + bytes.fromhex("d41d8cd98f00b204e9800998ecf8427e")
    return segment(0xed, data)


def adobe_metadata(dpi=300):
    """Single Photoshop resolution, XMP and explicit Adobe YCbCr markers."""
    resolution = b"Photoshop 3.0\0" + b"8BIM" + struct.pack(">HHI", 0x03ed, 0, 16)
    resolution += struct.pack(">IHH", dpi << 16, 1, 1) * 2
    packet = (b'http://ns.adobe.com/xap/1.0/\0<?xpacket begin="\xef\xbb\xbf" id="W5M0MpCehiHzreSzNTczkc9d"?>\n'
              b'<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Test">'
              b'<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
              b'<rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/"\n'
              b' xmlns:xmpGImg="http://ns.adobe.com/xap/1.0/g/img/">'
              b'<xmp:CreatorTool>Test &amp; demo</xmp:CreatorTool>'
              b'<xmp:Thumbnails><rdf:Alt><rdf:li rdf:parseType="Resource">'
              b'<xmpGImg:format>JPEG</xmpGImg:format><xmpGImg:image>AAAA&#xA;</xmpGImg:image>'
              b'</rdf:li></rdf:Alt></xmp:Thumbnails></rdf:Description>'
              b'<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">'
              b'<dc:format>image/jpeg</dc:format></rdf:Description>'
              b'</rdf:RDF></x:xmpmeta>\n  <?xpacket end="w"?>')
    return (segment(0xed, resolution), segment(0xe1, packet),
            segment(0xee, b"Adobe" + struct.pack(">HHHB", 100, 0xc000, 0, 1)))


def matrix_profile():
    """Make a small version-2 RGB matrix profile with a shared linear curve."""
    def xyz(x, y, z):
        return b"XYZ " + bytes(4) + struct.pack(">III", x, y, z)

    white = xyz(0xf6d6, 0x10000, 0xd32d)
    curve = b"curv" + bytes(7) + b"\x02\0\0\xff\xff"
    tags = [(b"rXYZ", xyz(28578, 14581, 912)), (b"gXYZ", xyz(25241, 46981, 6362)),
            (b"bXYZ", xyz(9376, 3972, 46799)), (b"wtpt", white),
            (b"desc", b"desc" + bytes(7) + b"\x02X\0" + bytes(78)),
            (b"cprt", b"text" + bytes(4) + b"Test\0"),
            (b"rTRC", curve), (b"gTRC", curve), (b"bTRC", curve)]
    header = bytearray(132)
    header[8:24] = b"\x02\x10\0\0mntrRGB XYZ "
    header[24:36] = struct.pack(">6H", 2025, 1, 1, 0, 0, 0)
    header[36:40] = b"acsp"
    header[68:80] = white[8:]
    header[128:] = struct.pack(">I", len(tags))
    body = b""
    for tag, data in tags:
        start = 132 + 12 * len(tags) + len(body)
        if tag in (b"gTRC", b"bTRC"):
            start -= len(curve)
        else:
            body += data + bytes(-len(data) % 4)
        header.extend(tag + struct.pack(">II", start, len(data)))
    header[:4] = struct.pack(">I", len(header) + len(body))
    return bytes(header) + body


VECTOR = (
    b'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 40">'
    b'<rect x="2" y="2" width="76" height="36" fill="#264a80"/>'
    b'<g fill="white" stroke="red" stroke-width="1.5" stroke-linejoin="round">'
    b'<path d="M8 25L18 10 26 30H9Z"></path><circle cx="61" cy="18" r="9"/>'
    b'<path d="M32 23 a8 8 0 0 1 16 0 q-8 12 -16 0Z"/></g></svg>'
)


STYLED_VECTOR = (
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 40">'
    '<defs/><title>Color swatches</title><g id="图层" transform="translate(2 3) scale(.75)">'
    '<g opacity=".5" transform="matrix(1 0 0 1 4 2)">'
    '<rect width="25" height="16" style="fill:#458fa0;" fill="red"/>'
    '<rect width="24" height="20" x="12" fill="#888"/></g>'
    '<path fill="#035" stroke="#ace" fill-opacity=".4" stroke-opacity=".6" '
    'stroke-width="3" d="M46 8H60V32H46Z"/>'
    '<rect x="74" y="8" width="12" height="14" transform="rotate(90 80 14)" '
    'style="fill: orange; stroke: #555; stroke-width: 1px"/></g></svg>'
).encode()


CLIPPED_VECTOR = (
    b'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 40" '
    b'xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" inkscape:version="1.4" '
    b'xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd" '
    b'xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:cc="http://creativecommons.org/ns#" '
    b'xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
    b'<sodipodi:namedview id="view" pagecolor="#ffffff" inkscape:zoom="2"/>'
    b'<metadata><rdf:RDF><cc:Work rdf:about=""><dc:format>image/svg+xml</dc:format>'
    b'<dc:type rdf:resource="http://purl.org/dc/dcmitype/StillImage"/></cc:Work></rdf:RDF></metadata>'
    b'<defs id="defs"><clipPath id="window" clipPathUnits="userSpaceOnUse">'
    b'<path d="M4 4H24V28H4Z"/></clipPath></defs>'
    b'<g clip-path="url(#window)" transform="translate(4 0)">'
    b'<rect width="36" height="32" fill="#3d69cc"/></g>'
    b'<g transform="translate(40 4)" clip-path="url(#window)">'
    b'<rect width="36" height="32" fill="#ff9933"/></g>'
    b'<rect x="34" y="36" width="10" height="4" fill="red"/></svg>'
)


CLASS_ICON = (
    b'<svg xmlns="http://www.w3.org/2000/svg" x="0px" y="0px" '
    b'viewBox="0 0 24 24" style="enable-background:new 0 0 24 24;">'
    b'<style type="text/css">.base{fill:#257;} .mark{fill:#ffe;}</style>'
    b'<path class="base" d="M0 0H24V24H0Z"/>'
    b'<g class="mark"><path d="M12 4L20 12L12 20L4 12Z"/></g></svg>'
)


AXIAL = (
    b'<svg xmlns="http://www.w3.org/2000/svg" width="60" height="32" viewBox="0 0 32 24">'
    b'<defs><style>.edge,.panel{stroke:#a55;stroke-width:.5px;fill:none}'
    b'.panel{fill:url(#fade)}</style>'
    b'<linearGradient id="fade" x1="1" y1="2" x2="30" y2="2" gradientUnits="userSpaceOnUse">'
    b'<stop offset=".2" stop-color="#00f"/><stop offset=".6" stop-color="#f90"/>'
    b'<stop offset="100%" stop-color="#fff"/></linearGradient></defs>'
    b'<rect class="panel" x="1" y="1" width="30" height="22"/>'
    b'<circle class="edge" cx="16" cy="12" r="7"/></svg>'
)


class ImageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.src = self.root / "main.typ"
        self.pdf = self.root / "out.pdf"
        self.svg = self.root / "out.svg"
        self.fig = self.root / "plot.png"
        self.fig.write_bytes(png())
        self.env = dict(os.environ, XDG_CACHE_HOME=str(self.root / "cache"))
        for key in ("TYPST_IGNORE_EMBEDDED_FONTS", "TYPST_FONT_PATHS", "TYPRST_FONT_PATHS"):
            self.env.pop(key, None)

    def render(self, body='#image("plot.png")', status=0, output=None):
        self.src.write_text('#set page(width:120pt,height:80pt,margin:10pt)\n' + body + '\n', encoding="utf-8")
        result = subprocess.run([BINARY, "build", self.src, "--engine", "native", "-o",
                                 output or self.pdf, "--svg", self.svg],
                                timeout=10, capture_output=True, env=self.env)
        self.assertEqual(result.returncode, status, result.stderr.decode(errors="replace"))
        self.assertNotIn(b"blood trap", result.stderr)

    def test_image_bytes_detect_and_share(self):
        source = (b'<svg xmlns="http://www.w3.org/2000/svg" width="8" height="6">'
                  b'<defs><style>.ink { fill: #357abe; }</style></defs>'
                  b'<rect class="ink" width="8" height="6"/></svg>')
        for kind, data in (("png", png()), ("jpg", jpeg()), ("svg", source)):
            with self.subTest(kind=kind):
                (self.root / "blob").write_bytes(data)
                self.render('#let data = read("blob", encoding: none)\n#image(data)\n'
                            f'#image(data, format:"{kind}")')
                self.assertEqual(self.pdf.read_bytes().count(b"/I1 Do"), 2)
                images = ET.parse(self.svg).findall("{http://www.w3.org/2000/svg}image")
                self.assertEqual(len(images), 2)
                for image in images:
                    self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), data)
        for block in (b"<script/>", b"<style>.b { fill:url(unsafe) }</style>", b"<g/>"):
            (self.root / "blob").write_bytes(source.replace(b"</defs>", block + b"</defs>"))
            self.render('#image(read("blob", encoding:none))', status=1)

    def test_raw_images_and_preview_samples(self):
        for encoding, channels, color in (("luma8", 1, 0), ("lumaa8", 2, 4),
                                          ("rgb8", 3, 2), ("rgba8", 4, 6)):
            with self.subTest(encoding=encoding):
                n = 6 * channels
                self.render(f'#image(bytes(range({n}).map(x => x * 10)), '
                            f'format:(encoding:"{encoding}", width:3, height:2), width:30pt)')
                self.assertEqual(b"/SMask" in self.pdf.read_bytes(), channels in (2, 4))
                image = ET.parse(self.svg).find("{http://www.w3.org/2000/svg}image")
                self.assertEqual((image.get("width"), image.get("height")), ("30", "20"))
                prefix, payload = image.get("href").split(",")
                self.assertEqual(prefix, "data:image/png;base64")
                data = base64.b64decode(payload)
                header = struct.pack(">IIBBBBB", 3, 2, 8, color, 0, 0, 0)
                stream = data[41:-16]
                self.assertEqual(data, MAGIC + chunk(b"IHDR", header) + chunk(b"IDAT", stream)
                                 + chunk(b"IEND", b""))
                pixels = bytes(x * 10 for x in range(n))
                self.assertEqual(zlib.decompress(stream), b"\0" + pixels[:n//2] + b"\0" + pixels[n//2:])
                if TYPST and fitz:
                    ref = self.root / "ref.pdf"
                    subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, ref],
                                   env=self.env, timeout=20, check=True, capture_output=True)
                    with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
                        self.assertEqual(expected[0].get_pixmap(dpi=144).samples,
                                         actual[0].get_pixmap(dpi=144).samples)

    def test_bytes_validation_is_lazy_and_checks_the_format(self):
        self.render('#let unused = image(bytes((1,2)), format:"png")\nText.')
        for fmt in ('"png"', '"jpeg"', 'none', '(encoding:"luma8", width:0, height:1)',
                    '(encoding:"rgb8", width:2, height:2)', '(encoding:"luma8", width:2.0, height:1)',
                    '(encoding:"rgb8", width:8192, height:8192)', '(encoding:"luma8", width:2)',
                    '(encoding:"luma8", width:2, height:1, extra:true)'):
            with self.subTest(fmt=fmt):
                self.render(f'#image(bytes((1,2)), format:{fmt})', status=1)
        self.render('#let data = read("plot.png", encoding:none)\n#image(data)\n'
                    '#image(data, format:"jpg")', status=1)
        self.render('#image(read("plot.png", encoding:none))', status=2, output=self.fig)
        self.assertEqual(self.fig.read_bytes(), png())

    def test_shared_svg_form_and_source_preview(self):
        source = self.root / "mark.svg"
        source.write_bytes(VECTOR)
        self.render('#align(center)[#image("mark.svg",width:36pt)]\n'
                    '#pagebreak()\n#image("plot.png")\n#image("mark.svg",height:10pt)')
        pdf = self.pdf.read_bytes()
        self.assertEqual(pdf.count(b"/Subtype /Form"), 1)
        self.assertEqual(pdf.count(b"/Subtype /Image"), 1)
        self.assertEqual(pdf.count(b"/I1 Do"), 2)
        self.assertEqual(pdf.count(b"/I2 Do"), 1)
        svg = ET.parse(self.svg).getroot()
        images = svg.findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual(len(images), 3)
        for image in (images[0], images[2]):
            prefix, raw = image.get("href").split(",", 1)
            self.assertEqual(prefix, "data:image/svg+xml;base64")
            self.assertEqual(base64.b64decode(raw), VECTOR)
        self.assertEqual((images[0].get("x"), images[0].get("y")), ("42", "10"))
        self.render('#image("mark.svg")', output=source, status=2)
        self.assertEqual(source.read_bytes(), VECTOR)

    def test_svg_text_reuses_bundled_fonts_inside_form(self):
        self.env["TYPST_IGNORE_SYSTEM_FONTS"] = "true"
        source = self.root / "plot.svg"
        source.write_bytes(
            b'<svg xmlns="http://www.w3.org/2000/svg" width="180" height="62">'
            b'<text font-family="Missing, Libertinus Serif" font-size="14pt" '
            b'font-style="italic" text-decoration="underline" fill="#fe3400">'
            b'<tspan x="6" y="18">To office</tspan></text>'
            b'<g transform="translate(4 2)"><text font-family="DejaVu Sans Mono" '
            b'font-size="16" font-weight="bold" transform="rotate(-4)" '
            b'x="4" y="48">A curved line.</text></g></svg>')
        self.render('Main.\n#image("plot.svg",width:90pt)\n#pagebreak()\n#image("plot.svg",width:72pt)')
        pdf = self.pdf.read_bytes()
        self.assertEqual(pdf.count(b"/Subtype /Form"), 1)
        self.assertIn(b"/Font << /F2 ", pdf)
        self.assertIn(b"/F5 ", pdf)
        self.assertEqual(pdf.count(b"/I1 Do"), 2)
        for elem in ET.parse(self.svg).findall(".//{*}image"):
            self.assertEqual(base64.b64decode(elem.get("href").split(",")[1]), source.read_bytes())
        if TYPST and fitz:
            ref = self.root / "ref.pdf"
            subprocess.run([TYPST, "compile", self.src, ref], check=True, timeout=15, env=self.env)
            with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
                self.assertEqual(len(actual), 2)
                self.assertEqual(len(expected), len(actual))
                for a, b in zip(expected, actual):
                    def glyphs(page):
                        return [(c, x, y) for t in page.get_texttrace()
                                for c, _, (x, y), _ in t["chars"]]
                    left, right = glyphs(a), glyphs(b)
                    self.assertGreater(len(left), 16)
                    self.assertEqual(len(left), len(right))
                    for (ch, x, y), (code, u, v) in zip(left, right):
                        self.assertEqual(ch, code)
                        self.assertAlmostEqual(x, u, delta=0.01)
                        self.assertAlmostEqual(y, v, delta=0.01)

    @unittest.skipUnless(TYPST and shutil.which("pdftotext"), "needs Typst and pdftotext")
    def test_rotated_label_extraction_after_repeated_placements(self):
        self.env["TYPST_IGNORE_SYSTEM_FONTS"] = "true"
        source = self.root / "plot.svg"
        source.write_text(
            '<svg xmlns="http://www.w3.org/2000/svg" width="550" height="356">'
            '<text x="34" y="44" font-size="24">Height</text>'
            '<text x="34" y="73" font-size="24">Height</text>'
            '<text x="34" y="102" font-size="24">Height</text>'
            '<text transform="translate(428.859 89.5114) rotate(-38.8045)" '
            'font-family="DejaVu Sans Mono" font-size="24" font-weight="bold" '
            'fill="#2b80ff"><tspan x="0" y="22.3086">Curve</tspan></text></svg>',
            encoding="utf-8")
        self.render('#set page("a4",margin:auto)\n#image("plot.svg")\n#image("plot.svg")')
        reference = self.root / "typst.pdf"
        subprocess.run([TYPST, "compile", self.src, reference], env=self.env, timeout=15, check=True)

        def extract(path):
            return subprocess.check_output(["pdftotext", "-layout", path, "-"], timeout=10)

        self.assertEqual(extract(self.pdf), extract(reference))

    def test_svg_text_requires_deterministic_styling(self):
        self.env["TYPST_IGNORE_SYSTEM_FONTS"] = "true"
        source = self.root / "plot.svg"
        for body in ('<text font-size="8">mixed <tspan>text</tspan></text>',
                     '<text font-size="8" font-size="9">A</text>',
                     '<text font-size="8" fill-opacity="0.1">A</text>',
                     '<text font-size="8" text-anchor="end">A</text>',
                     '<text font-size="8">café</text>',
                     '<text font-size="8">unfinished',
                     '<text font-size="8" font-family="New Computer Modern Math">A</text>'):
            with self.subTest(body=body):
                source.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="12">'
                                  + body + '</svg>', encoding="utf-8")
                self.render('#image("plot.svg")', status=1)
        self.env["TYPST_IGNORE_SYSTEM_FONTS"] = "false"
        source.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="12">'
                          '<text font-size="8" y="10">A</text></svg>', encoding="utf-8")
        self.render('#image("plot.svg")', status=1)

    def test_inline_images_share_data_but_keep_distinct_descriptions(self):
        (self.root / "icon.svg").write_bytes(CLASS_ICON)
        self.render('#box(baseline:-0.08em, image("icon.svg",height:1em,alt:"First & <mark>")) Here.\n'
                    '#pagebreak()\n#box[#image("icon.svg",height:1em,alt:"Café")] There.')
        pdf = self.pdf.read_bytes()
        self.assertEqual(pdf.count(b"/I1 Do"), 2)
        self.assertEqual(pdf.count(b"/Subtype /Form"), 1)
        self.assertIn(b"/Figure <</Alt (First & <mark>)>> BDC", pdf)
        self.assertIn(b"/Alt (\xfe\xff" + "Café".encode("utf-16-be") + b")", pdf)
        images = ET.parse(self.svg).findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual([i.get("aria-label") for i in images], ["First & <mark>", "Café"])
        self.assertEqual(images[0].get("width"), "11")
        self.assertEqual(images[0].get("href"), images[1].get("href"))

    @unittest.skipUnless(fitz and TYPST, "requires Typst and PyMuPDF")
    def test_visible_origin_after_inline_image(self):
        from compare_layout import lines

        (self.root / "icon.svg").write_bytes(CLASS_ICON)
        self.render('#box(image("icon.svg", height:1em)) Here.')
        ref = self.root / "reference.pdf"
        subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, ref],
                       env=self.env, timeout=15, capture_output=True, check=True)
        with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
            a, b = lines(actual[0]), lines(expected[0])
            self.assertEqual([r.text for r in a], ["Here."])
            self.assertEqual(a[0].text, b[0].text)
            self.assertAlmostEqual(b[0].x, 23.75, delta=0.01)
            self.assertAlmostEqual(a[0].x, b[0].x, delta=0.01)
            self.assertAlmostEqual(a[0].y, b[0].y, delta=0.01)

    @unittest.skipUnless(fitz and TYPST, "requires Typst and PyMuPDF")
    def test_inline_image_gap_precision(self):
        # A half-millipoint shift at this origin moves a word across a pixel boundary.
        (self.root / "plain.jpg").write_bytes(jpeg())
        icon = '#box(inset:(top:1pt,bottom:3pt),image("plain.jpg",width:13pt))'
        self.render('#set page(width:320pt,height:217pt,margin:11pt)\n'
                    f'#set text(size:12.3pt)\nA {icon} {icon} End.')
        ref = self.root / "reference.pdf"
        subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, ref],
                       env=self.env, timeout=15, capture_output=True, check=True)
        with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
            clip = fitz.Rect(53, 10, 100, 35)
            self.assertEqual(actual[0].get_pixmap(dpi=144, clip=clip).samples,
                             expected[0].get_pixmap(dpi=144, clip=clip).samples)

    def test_cover_contain_stretch_and_scoped_defaults(self):
        self.render('#set image(width:20pt,height:30pt,alt:"Logo")\n'
                    '#image("plot.png")\n#pagebreak()\n'
                    '#[#set image(fit:"contain")\n#image("plot.png",alt:none)]\n'
                    '#pagebreak()\n#image("plot.png",fit:"stretch")')
        pdf = self.pdf.read_bytes()
        self.assertEqual(pdf.count(b"/Subtype /Image"), 1)
        self.assertEqual(pdf.count(b"/I1 Do"), 3)
        self.assertEqual(pdf.count(b"/Alt (Logo)"), 2)
        svg = ET.parse(self.svg).getroot()

        def bounds(e):
            return tuple(float(e.get(key)) for key in ("x", "y", "width", "height"))

        clip = svg.find("{http://www.w3.org/2000/svg}svg")
        self.assertEqual(clip.get("overflow"), "hidden")
        self.assertEqual(bounds(clip), (10, 10, 20, 30))
        images = svg.findall(".//{http://www.w3.org/2000/svg}image")
        self.assertEqual([bounds(e) for e in images], [(-20, 0, 60, 30), (10, 110, 20, 10), (10, 190, 20, 30)])
        self.assertEqual([e.get("aria-label") for e in images], ["Logo", None, "Logo"])

    def test_graphic_only_box_embeds_no_unused_font(self):
        self.render('#box(image("plot.png"))')
        self.assertNotIn(b"/Type /Font ", self.pdf.read_bytes())
        self.assertNotIn(b"<text ", self.svg.read_bytes())
        self.render('A #box(image("plot.png")) label.')
        self.assertIn(b"/Type /Font ", self.pdf.read_bytes())
        self.assertEqual(self.svg.read_bytes().count(b"<text "), 2)

    def test_image_in_block_and_rectangle(self):
        self.render('#block(width:32pt, height:24pt, clip:true, '
                    'image("plot.png", width:60pt, height:48pt, fit:"stretch"))\n'
                    '#pagebreak()\n#rect(inset:2pt)[#image("plot.png")]')
        data = self.pdf.read_bytes()
        self.assertEqual(data.count(b"/I1 Do"), 2)
        self.assertEqual(data.count(b"/Subtype /Image"), 1)
        self.assertIn(b"32 24 re W n", data)
        svg = ET.parse(self.svg)
        self.assertEqual(len(svg.findall(".//{http://www.w3.org/2000/svg}image")), 2)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_vertical_alignment_and_image_clipping(self):
        self.render('#set align(bottom + right)\n'
                    '#block(width:42pt, height:30pt, stroke:red+2pt, clip:true, '
                    'image("plot.png", width:64pt, height:54pt))\n'
                    '#pagebreak()\n#rect(width:52pt, height:36pt, inset:3pt)[#image("plot.png")]\n'
                    '#pagebreak()\n#set align(center + horizon)\n'
                    '#box(width:51pt, height:22pt, clip:true, image("plot.png", width:74pt))')
        ref = self.root / "ref.pdf"
        subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, ref],
                       env=self.env, timeout=20, check=True, capture_output=True)
        with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
            self.assertEqual(len(actual), 3)
            for a, b in zip(expected, actual, strict=True):
                self.assertEqual(a.get_pixmap(dpi=144).samples, b.get_pixmap(dpi=144).samples)

    def test_box_clips_at_inside_of_stroke(self):
        self.render('#box(width:20pt,height:14pt,stroke:2pt+red,clip:true,'
                    'image("plot.png",width:44pt,height:18pt,fit:"stretch"))')
        svg = ET.parse(self.svg).getroot()
        clip = svg.find("{http://www.w3.org/2000/svg}svg")
        self.assertEqual([clip.get(k) for k in ("x", "y", "width", "height")], ["11", "11", "18", "12"])
        for bad in ('#image("plot.png",fit:"fill")', '#set image(fit:"None")',
                    '#image("plot.png",fit:auto)', '#set image(stroke:red)',
                    '#box(width:20pt,height:14pt,radius:2pt,clip:true,image("plot.png"))'):
            self.render(bad, status=1)

    def test_image_value_keeps_its_module_path_inside_a_box(self):
        child = self.root / "assets"
        child.mkdir()
        (child / "flag.png").write_bytes(png())
        (child / "icons.typ").write_text('#let flag=image("flag.png",alt:"Flag")', encoding="utf-8")
        self.render('#import "assets/icons.typ": flag\nFirst #box(flag) last.')
        self.assertIn(b"/Alt (Flag)", self.pdf.read_bytes())

    def test_svg_gradient_and_shared_classes(self):
        (self.root / "mark.svg").write_bytes(AXIAL)
        self.render('#image("mark.svg")\n#pagebreak()\n#image("mark.svg", width:48pt)')
        data = self.pdf.read_bytes()
        self.assertEqual(data.count(b"/PatternType 2"), 1)
        self.assertEqual(data.count(b"/ShadingType 2"), 1)
        self.assertEqual(data.count(b"/I1 Do"), 2)
        image = ET.parse(self.svg).find("{http://www.w3.org/2000/svg}image")
        self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), AXIAL)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_svg_gradient_matches_typst(self):
        self.check_vector(AXIAL)
        self.check_vector(AXIAL.replace(b'y2="2"', b'y2="19"'))

    def test_svg_gradient_validation(self):
        for key, value in (
            (b"url(#fade)", b"url(file.svg#fade)"),
            (b"url(#fade)", b"url(#other)"),
            (b"<circle ", b'<circle id="fade" '),
            (b"userSpaceOnUse", b"objectBoundingBox"),
            (b'offset=".6"', b'offset=".1"'),
            (b'offset=".6"', b'offset="2"'),
            (b'offset=".6"', b'offset="0.6" offset=".6"'),
            (b'offset=".6"', b'offset=".6" stop-opacity=".5"'),
            (b'<stop ', b'<stop href="file.svg" '),
            (b'<linearGradient ', b'<linearGradient gradientTransform="rotate(25)" '),
            (b'<rect class="panel"', b'<rect transform="translate(1)" class="panel"'),
            (b'.edge,.panel', b'.edge,.edge'),
        ):
            with self.subTest(value=value):
                self.assertIn(key, AXIAL)
                (self.root / "mark.svg").write_bytes(AXIAL.replace(key, value))
                self.render('#image("mark.svg")', status=1)

    def test_user_space_clip_and_editor_metadata(self):
        (self.root / "mark.svg").write_bytes(CLIPPED_VECTOR)
        self.render('#image("mark.svg")')
        self.assertEqual(self.pdf.read_bytes().count(b"W n\n"), 2)
        image = ET.parse(self.svg).find("{http://www.w3.org/2000/svg}image")
        self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), CLIPPED_VECTOR)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_local_group_clip_matches_typst(self):
        self.check_vector(CLIPPED_VECTOR)
        rect = b'<rect x="4" y="4" width="20" height="24"/>'
        self.check_vector(CLIPPED_VECTOR.replace(b'<path d="M4 4H24V28H4Z"/>', rect))

    def test_only_standard_public_dtds_are_erased_from_previews(self):
        source = self.root / "mark.svg"
        prefix = b'<?xml version="1.0"?>\n<!-- Vector export -->\n'
        old = (b'<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.0//EN" '
               b'"http://www.w3.org/TR/2001/REC-SVG-20010904/DTD/svg10.dtd">')
        new = (b'<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN"\n  '
               b'"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">')
        for header in (old, new):
            source.write_bytes(prefix + header + VECTOR)
            self.render('#image("mark.svg")')
            image = ET.parse(self.svg).find("{http://www.w3.org/2000/svg}image")
            preview = base64.b64decode(image.get("href").split(",")[1])
            self.assertNotIn(b"<!DOCTYPE", preview)
            self.assertNotIn(b".dtd", preview)
            self.assertEqual(preview, prefix + b" " * len(header) + VECTOR)
            self.assertEqual(source.read_bytes(), prefix + header + VECTOR)
        for header in (new + old, old[:-1], new.replace(b"1.1//EN", b"1.0//EN"),
                       new.replace(b"www.w3.org", b"invalid.example"),
                       new[:-1] + b' [<!ENTITY x "abc">]>',
                       b'<!DOCTYPE svg SYSTEM "local.dtd">'):
            with self.subTest(header=header):
                source.write_bytes(prefix + header + VECTOR)
                self.render('#image("mark.svg")', status=1)

    def test_foreign_styles_must_be_inert(self):
        source = self.root / "mark.svg"
        body = VECTOR.replace(b"<svg ", b'<svg xmlns:xhtml="http://www.w3.org/1999/xhtml" ')
        for css, status in (
            (b'span.note::after { content: attr(data-label); }', 0),
            (b'rt::before{content:attr(data-info)}', 0),
            (b'path {fill:red}', 1),
            (b'path::before { content: attr(data-label); }', 1),
            (b'rt::before { content: attr(data-label); } g{opacity:.5}', 1),
            (b'rt::after { content: url(https://invalid.example); }', 1),
            (b'@import "other.css";', 1),
        ):
            with self.subTest(css=css):
                xml = body.replace(b"</svg>", b"<xhtml:style>" + css + b"</xhtml:style></svg>")
                source.write_bytes(xml)
                self.render('#image("mark.svg")', status=status)

    def test_vector_metadata_and_local_reference_guards(self):
        source = self.root / "mark.svg"
        for before, after in (
            (b"xmlns:inkscape", b"xmlns:other"),
            (b"xmlns:sodipodi", b"other"),
            (b"purl.org/dc/elements/1.1/", b"invalid.example"),
            (b"inkscape:zoom", b"onclick"),
            (b"inkscape:zoom", b"pagecolor"),
            (b"rdf:about", b"href"),
            (b"image/svg+xml", b"<script/>"),
            (b"image/svg+xml", b"&amp;"),
            (b"</metadata>", b"<path d='M1 2H3'/></metadata>"),
            (b"StillImage", b"Other"),
            (b"</rdf:RDF>", b"</dc:type>"),
            (b"userSpaceOnUse", b"objectBoundingBox"),
            (b"url(#window)", b"url(#other)"),
            (b"url(#window)", b"url(file.svg#window)"),
            (b'id="view"', b"id='window'"),
            (b'width="36"', b'id="window" width="36"'),
            (b"clipPathUnits", b"transform"),
            (b'<path d=', b'<path class="alt" d='),
            (b'<path d=', b'<path clip-rule="evenodd" d='),
            (b"</clipPath>", b"<path d='M1 2H3'/></clipPath>"),
            (b"</defs>", b"<clipPath id='second'/></defs>"),
        ):
            with self.subTest(before=before, after=after):
                self.assertIn(before, CLIPPED_VECTOR)
                source.write_bytes(CLIPPED_VECTOR.replace(before, after, 1))
                self.render('#image("mark.svg")', status=1)

    def test_svg_rejects_unsupported_or_malformed_content(self):
        source = self.root / "mark.svg"
        for element in (
            '<text x="1">label</text>', '<style>path {fill:red}</style>',
            '<style>.mark {fill:url(https://invalid.example/a)}</style>',
            '<style>.mark{fill:red}.mark:hover{fill:blue}</style>',
            '<style>.x{fill:red}</style><g class="x y"/>',
            '<style>.a{fill:red}</style><style>.b{fill:blue}</style>',
            '<style>.one,rect{stroke:red}</style>',
            '<style>.bad{fill:black;display:none}</style>',
            '<image href="other.svg"/>', '<use href="#path"/>', '<script/>',
            '<path fill="url(#p)" d="M0 0L2 2"/>', '<g transform="scale(0)"/>',
            '<g transform="scale(2 1 3)"/>', '<g transform="rotate(90,1)"/>',
            '<g transform="matrix(1,1,1,1,0,0)"/>', '<g transform="translate(1,)"/>',
            '<g transform="' + 'scale(1) ' * 33 + '"/>',
            '<g transform="scale(100)"><g transform="scale(100)"/></g>',
            '<g style="fill:url(https://invalid.example/a)"/>', '<g style="opacity:0.5!important"/>',
            '<g style="fill:red;fill:blue"/>', '<g style="stroke-width:2" style="fill:#abc"/>',
            '<g onclick="alert(1)"/>', '<defs><script/></defs>', '<title><style/></title>',
            '<g opacity=".7"><path opacity=".5" d="M1 2L3 4"/></g>',
            '<g opacity=".5" transform="rotate(30)"><rect width="12" height="5"/></g>',
            '<g fill-opacity="-1"/>', '<rect width="3" width="4" height="3"/>',
            '<rect width="3 " height="4"/>', '<g></svg>', '<rect></circle>',
            '<path d="M12 3L"/>', '<path d="M0 0A3 3 0 2 1 5 5"/>',
            '<path d="M1 1 L1 1" stroke="red" stroke-linecap="round"/>',
            '<line stroke-width="0.00001"/>', '<circle r="1e99"/>',
            '<g>' * 35 + '</g>' * 35,
        ):
            with self.subTest(element=element):
                source.write_text('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">'
                                  + element + '</svg>', encoding="utf-8")
                self.render('#image("mark.svg")', status=1)

    def test_vector_layer_limit_and_following_images(self):
        source = self.root / "mark.svg"
        (self.root / "more.svg").write_bytes(VECTOR)
        shapes = [f'<rect width="3" height="4" opacity="0.{i:02}"/>' for i in range(1, 66)]
        for count in (64, 65):
            source.write_text('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">'
                              + ''.join(shapes[:count]) + '</svg>', encoding="utf-8")
            self.render('#image("mark.svg")\n#image("plot.png")\n#image("more.svg")',
                        status=0 if count == 64 else 1)
            if count == 64:
                pdf = self.pdf.read_bytes()
            else:
                self.assertEqual(self.pdf.read_bytes(), pdf)
        self.assertEqual(pdf.count(b"/Subtype /Form"), 66)
        self.assertEqual(pdf.count(b"/Subtype /Image"), 1)
        self.assertEqual(pdf.count(b"/Group << /S /Transparency"), 64)
        if fitz:
            with fitz.open(self.pdf) as doc:
                self.assertFalse(doc.is_repaired)
                self.assertEqual(sum(len(page.get_images()) for page in doc), len(doc))

    @unittest.skipUnless(TYPST, "requires Typst")
    def test_vector_skew_delegates_the_whole_document(self):
        (self.root / "mark.svg").write_bytes(VECTOR.replace(b"<g ", b'<g transform="skewX(12)" '))
        env = dict(self.env, SOURCE_DATE_EPOCH="1700000000", TYPST_IGNORE_SYSTEM_FONTS="true",
                   TYPRST_TYPST=str(TYPST))
        self.render('Before\n\n#image("mark.svg")\n\nAfter', status=1)
        reference = subprocess.run([TYPST, "compile", self.src, "-"], env=env,
                                   check=True, timeout=20, capture_output=True)
        auto = subprocess.run([BINARY, "compile", self.src, "-", "--timing"], env=env,
                              check=True, timeout=20, capture_output=True)
        self.assertIn(b"engine=typst", auto.stderr)
        self.assertEqual(auto.stdout, reference.stdout)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_vector_layout_and_raster_match_typst(self):
        self.check_vector(VECTOR)

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_vector_styles_transforms_and_opacity_match_typst(self):
        self.check_vector(STYLED_VECTOR, transformed=True)
        pdf = self.pdf.read_bytes()
        for name in (b"Gray", b"RGB"):
            refs = re.findall(rb"/Default" + name + rb" \[/ICCBased (\d+) 0 R", pdf)
            self.assertEqual(len(refs), 3)
            self.assertEqual(len(set(refs)), 1)

    def check_vector(self, source, transformed=False):
        (self.root / "mark.svg").write_bytes(source)
        self.render('#image("mark.svg")\n#pagebreak()\n#align(right)[#image("mark.svg",width:48pt)]')
        ref = self.root / "reference.pdf"
        subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, ref],
                       env=self.env, timeout=20, check=True, capture_output=True)
        with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
            for a, b in zip(expected, actual, strict=True):
                self.assertEqual(len(a.get_drawings()), len(b.get_drawings()))
                for u, v in zip(a.get_drawings(), b.get_drawings(), strict=True):
                    for x, y in zip(u["rect"], v["rect"], strict=True):
                        self.assertAlmostEqual(x, y, delta=0.01)
                left, right = (p.get_pixmap(dpi=144).samples for p in (a, b))
                delta = (abs(x-y) for x, y in zip(left, right, strict=True))
                if transformed and a.number == 1:
                    # The second placement composes nested matrices at
                    # fractional scale. Compare relative to reference ink.
                    self.assertLessEqual(sum(delta), 0.01 * sum(255-x for x in left))
                else:
                    self.assertLessEqual(max(delta), 2)

    def test_shared_png_stream_and_stacked_preview(self):
        self.render('#align(center)[#image("plot.png", width:36pt)]\n'
                    '#pagebreak()\n#image("plot.png", height:10pt)')
        pdf = self.pdf.read_bytes()
        self.assertEqual(pdf.count(b"/Subtype /Image"), 1)
        self.assertEqual(pdf.count(STREAM), 1)
        self.assertEqual(pdf.count(b"/DefaultRGB [/ICCBased "), 1)
        self.assertIn(b"/Predictor 15 /Columns 8 /Colors 3", pdf)
        self.assertIn(b"36 0 0 18 42 52 cm /I1 Do", pdf)
        self.assertIn(b"20 0 0 10 10 60 cm /I1 Do", pdf)
        svg = ET.parse(self.svg).getroot()
        self.assertEqual(svg.get("viewBox"), "0 0 120 170")
        images = svg.findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual([(e.get("x"), e.get("y")) for e in images], [("42", "10"), ("10", "100")])
        for image in images:
            self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), png())

    def test_png_single_and_fragmented_idat_streams(self):
        prefix = png()[:33] + chunk(b"pHYs", struct.pack(">IIB", 5669, 5669, 1))
        for parts in ((STREAM,), (b"", STREAM[:2], b"", STREAM[2:5], STREAM[5:], b"")):
            data = prefix + b"".join(chunk(b"IDAT", p) for p in parts) + chunk(b"IEND", b"")
            self.fig.write_bytes(data)
            self.render()
            self.assertEqual(self.pdf.read_bytes().count(STREAM), 1)
            image = ET.parse(self.svg).find(".//{http://www.w3.org/2000/svg}image")
            self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), data)
            self.fig.write_bytes(data + b"x")
            self.render(status=1)

    def test_png_stored_blocks_cross_scanlines(self):
        def stored(rows):
            parts = (rows[:1], b"", rows[1:24], rows[24:25], rows[25:])
            blocks = b"".join(struct.pack("<BHH", int(i == len(parts)-1), len(p), 65535-len(p)) + p
                              for i, p in enumerate(parts))
            return b"\x78\x01" + blocks + struct.pack(">I", zlib.adler32(rows))

        data = stored(RAW)
        self.fig.write_bytes(png(data))
        self.render()
        self.assertEqual(self.pdf.read_bytes().count(data), 1)
        for invalid in (data[:-1] + bytes([data[-1] ^ 1]), data + b"\0",
                        data[:5] + b"\0\0" + data[7:], stored(RAW + b"\0"), stored(RAW[:-1]),
                        stored(RAW[:25] + b"\5" + RAW[26:])):
            self.fig.write_bytes(png(invalid))
            self.render(status=1)

    def test_palette_filter_depth_and_transparency(self):
        # Both rows and predictors cross byte boundaries at odd widths.
        for depth in (1, 2, 4, 8):
            size = 1 << depth
            colors = bytes((i * 61 + 29) % 256 for i in range(3 * size))
            for alphas in (b"", bytes((i * 119) % 256 for i in range(size - 1))):
                raw, color, mask = bytearray(), bytearray(), bytearray()
                prev = bytes((17 * depth + 7) // 8)
                for f in range(5):
                    row = bytearray(len(prev))
                    color.append(0)
                    mask.append(0)
                    for x in range(17):
                        index = (x * 181 + f * 3) % size
                        bit = x * depth
                        row[bit // 8] |= index << (8 - depth - (bit % 8))
                        color.extend(colors[index * 3:index * 3 + 3])
                        mask.append(alphas[index] if index < len(alphas) else 255)
                    raw.append(f)
                    for i, value in enumerate(row):
                        a, b, c = row[i - 1] if i else 0, prev[i], prev[i - 1] if i else 0
                        paeth = min((a, b, c), key=lambda v: abs(a + b - c - v))
                        raw.append((value - (0, a, b, (a + b) // 2, paeth)[f]) % 256)
                    prev = row
                header = chunk(b"PLTE", colors) + (chunk(b"tRNS", alphas) if alphas else b"")
                data = png(zlib.compress(raw), w=17, h=5, color=3, depth=depth, extra=header)
                self.fig.write_bytes(data)
                self.render('#image("plot.png", width: 62pt)')
                pdf = self.pdf.read_bytes()
                planes = re.finditer(rb"/Subtype /Image /Width 17 /Height 5 [^\n]+? /Length (\d+) >>\nstream\n", pdf)
                self.assertEqual([zlib.decompress(pdf[m.end():m.end() + int(m[1])]) for m in planes],
                                 [color, mask] if alphas else [color])
                image = ET.parse(self.svg).find(".//{http://www.w3.org/2000/svg}image")
                self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), data)
                if TYPST and fitz:
                    ref = self.root / "ref.pdf"
                    subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, ref],
                                   env=self.env, timeout=20, check=True, capture_output=True)
                    with fitz.open(ref) as expected, fitz.open(self.pdf) as actual:
                        self.assertEqual(expected[0].get_pixmap(dpi=144).samples,
                                         actual[0].get_pixmap(dpi=144).samples)

    def test_invalid_indexed_png(self):
        palette = chunk(b"PLTE", bytes(6))
        alpha = chunk(b"tRNS", b"\x80")
        stream = zlib.compress(b"\0\x55")
        for header in (b"", alpha, alpha + palette, chunk(b"PLTE", b""),
                       chunk(b"PLTE", bytes(7)), chunk(b"PLTE", bytes(15)),
                       palette + palette, palette + alpha + alpha, palette + chunk(b"tRNS", b""),
                       palette + chunk(b"tRNS", bytes(3)), palette + chunk(b"sRGB", b"\0")):
            self.fig.write_bytes(png(stream, w=4, h=1, depth=2, color=3, extra=header))
            self.render(status=1)
        for raw in (b"\0\x56", b"\5\x00", b"\0", b"\0\x55\0"):
            self.fig.write_bytes(png(zlib.compress(raw), w=4, h=1, depth=2, color=3, extra=palette))
            self.render(status=1)
        # Low padding bits are not palette indices.
        data = png(zlib.compress(b"\0\x57"), w=3, h=1, depth=2, color=3, extra=palette)
        self.fig.write_bytes(data)
        self.render()
        self.fig.write_bytes(data[:-12] + alpha + data[-12:])
        self.render(status=1)

    def test_standard_png_color_chunks(self):
        gamma = chunk(b"gAMA", struct.pack(">I", 45455))
        white = chunk(b"cHRM", struct.pack(">8I", 31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000))
        for intent in range(4):
            rgb = chunk(b"sRGB", bytes([intent]))
            data = png(extra=(rgb, rgb + gamma, gamma + white + rgb, rgb + gamma + white)[intent])
            self.fig.write_bytes(data)
            self.render()
            self.assertIn(STREAM, self.pdf.read_bytes())
            image = ET.parse(self.svg).find(".//{http://www.w3.org/2000/svg}image")
            self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), data)
        for extra in (gamma, white, rgb * 2, rgb + gamma * 2, rgb + white * 2,
                      chunk(b"sRGB", b"\4"), chunk(b"sRGB", b""), rgb + chunk(b"gAMA", b"\0" * 4),
                      rgb + chunk(b"cHRM", b"\0" * 32), rgb + chunk(b"iCCP", b"test")):
            self.fig.write_bytes(png(extra=extra))
            self.render(status=1)
        self.fig.write_bytes(png()[:-12] + rgb + chunk(b"IEND", b""))
        self.render(status=1)

    def test_discarded_image_values_require_a_file_but_not_decoding(self):
        child = self.root / "assets"
        child.mkdir()
        (child / "unused.svg").write_bytes(b"not valid SVG")
        (child / "broken.png").write_bytes(b"")
        module = child / "logos.typ"
        module.write_text('#let bad = move(dy: 5pt, image("unused.svg", height: 50pt))\n'
                          '#let other = image("broken.png")', encoding="utf-8")
        prefix = '#import "assets/logos.typ": bad, other\n'
        self.render(prefix + 'No image.')
        self.assertNotIn(b"/Subtype /Image", self.pdf.read_bytes())
        for name in ("bad", "other"):
            self.render(prefix + f"#{name}", status=1)
        for expr in ('image("missing.svg")', 'image("plot.png", width: false)',
                     'move(dy: 3pt, image("missing.svg"))', 'move(dy: false, image("plot.png"))',
                     'move(dy: 3pt, image("plot.png", alt: 1))', 'image("plot.png", fit: "missing")'):
            self.render(f"#let unused = {expr}\nText.", status=1)
        (child / "unused.svg").write_bytes(VECTOR)
        self.render(prefix + '#bad')
        image = ET.parse(self.svg).find(".//{http://www.w3.org/2000/svg}image")
        self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), VECTOR)

    def test_alpha_masks_preserve_all_predictors_and_resource_ids(self):
        expected = []
        sources = []
        for channels in (3, 1):
            samples = bytearray()
            color = bytearray()
            alpha = bytearray()
            for f in range(5):
                samples.append(f)
                color.append(f)
                alpha.append(f)
                for x in range(7):
                    pixel = bytes(range(f + x, f + x + channels + 1))
                    samples.extend(pixel)
                    color.extend(pixel[:-1])
                    alpha.append(pixel[-1])
            expected.extend((color, alpha))
            data = png(zlib.compress(samples), w=7, h=5, color=channels + 3)
            (self.root / f"{channels}.png").write_bytes(data)
            sources.append(data)
        (self.root / "gray.jpg").write_bytes(jpeg())
        self.render('#image("3.png") #image("gray.jpg") #image("1.png")\n'
                    '#pagebreak()\n#image("plot.png") #image("3.png")')
        pdf = self.pdf.read_bytes()
        self.assertEqual(pdf.count(b"/Subtype /Image"), 6)
        self.assertEqual(pdf.count(b"/SMask "), 2)
        planes = re.finditer(rb"/Subtype /Image /Width 7 /Height 5 [^\n]+? /Length (\d+) >>\nstream\n", pdf)
        self.assertEqual([zlib.decompress(pdf[m.end():m.end() + int(m[1])]) for m in planes], expected)
        svg = ET.parse(self.svg).getroot()
        images = svg.findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual([base64.b64decode(e.get("href").split(",")[1]) for e in images],
                         [sources[0], jpeg(), sources[1], png(), sources[0]])
        if fitz:
            with fitz.open(self.pdf) as doc:
                self.assertFalse(doc.is_repaired)
                xrefs = [img["xref"] for page in doc for img in page.get_image_info(xrefs=True)]
                self.assertEqual(len(set(xrefs)), 4)
                self.assertEqual(xrefs[0], xrefs[-1])
                self.assertNotIn(0, xrefs)

    def test_shared_jpeg_stream_density_and_mixed_preview(self):
        data = jpeg(16, 8, 3, 0x22, dpi=144)
        (self.root / "photo.JPEG").write_bytes(data)
        self.render('#align(center)[#image("photo.JPEG")] #image("plot.png")\n'
                    '#pagebreak()\n#image("photo.JPEG", width:36pt)')
        pdf = self.pdf.read_bytes()
        self.assertEqual(pdf.count(b"/Subtype /Image"), 2)
        self.assertEqual(pdf.count(b"/DCTDecode"), 1)
        self.assertEqual(pdf.count(data), 1)
        self.assertIn(b"8 0 0 4 56 66 cm /I1 Do", pdf)
        self.assertIn(b"36 0 0 18 10 52 cm /I1 Do", pdf)
        svg = ET.parse(self.svg).getroot()
        images = svg.findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual(len(images), 3)
        for image in (images[0], images[2]):
            prefix, encoded = image.get("href").split(",")
            self.assertEqual(prefix, "data:image/jpeg;base64")
            self.assertEqual(base64.b64decode(encoded), data)

    def test_compact_rgb_jpeg(self):
        # Public domain sRGB-v2-micro.icc from saucecontrol/Compact-ICC-Profiles.
        profile = base64.b64decode(
            b"AAAByGxjbXMCEAAAbW50clJHQiBYWVogB+IAAwAUAAkADgAdYWNzcE1TRlQAAAAAc2F3c2N0cmwAAAAA"
            b"AAAAAAAAAAAAAPbWAAEAAAAA0y1oYW5knZEAPUCAsD1AdCyBnqUijgAAAAAAAAAAAAAAAAAAAAAAAAAA"
            b"AAAAAAAAAAAAAAAJZGVzYwAAAPAAAABfY3BydAAAAQwAAAAMd3RwdAAAARgAAAAUclhZWgAAASwAAAAU"
            b"Z1hZWgAAAUAAAAAUYlhZWgAAAVQAAAAUclRSQwAAAWgAAABgZ1RSQwAAAWgAAABgYlRSQwAAAWgAAABg"
            b"ZGVzYwAAAAAAAAAFdVJHQgAAAAAAAAAAAAAAAHRleHQAAAAAQ0MwAFhZWiAAAAAAAADzVAABAAAAARbJ"
            b"WFlaIAAAAAAAAG+gAAA48gAAA49YWVogAAAAAAAAYpYAALeJAAAY2lhZWiAAAAAAAAAkoAAAD4UAALbE"
            b"Y3VydgAAAAAAAAAqAAAAfAD4AZwCdQODBMkGTggSChgMYg70Ec8U9hhqHC4gQySsKWoufjPrObM/1kZX"
            b"TTZUdlwXZB1shnVWfo2ILJI2nKunjLLbvpnKx9dl5Hfx+f//"
        )
        source = jpeg(channels=3)

        def embed(data):
            return source[:20] + segment(0xe2, b"ICC_PROFILE\0\x01\x01" + data) + source[20:]

        original = embed(profile)
        photo = self.root / "photo.jpg"
        photo.write_bytes(original)
        self.render('#image("photo.jpg")')
        pdf = self.pdf.read_bytes()
        self.assertIn(original, pdf)
        self.assertIn(b"/ColorSpace [/ICCBased ", pdf)
        self.assertEqual(pdf.count(profile), 2)
        self.assertIn(base64.b64encode(original), self.svg.read_bytes())
        # Neither the profile's identifier nor its description alone is
        # enough to authorize the unusual tag layout.
        for offset in (84, 143, 252, 269, 360, 401, 455):
            altered = bytearray(profile)
            altered[offset] ^= 1
            photo.write_bytes(embed(altered))
            self.render('#image("photo.jpg")', status=1)
            self.assertEqual(self.pdf.read_bytes(), pdf)

    def test_progressive_and_profiled_jpeg(self):
        profile = matrix_profile()
        metadata = segment(0xe2, b"ICC_PROFILE\0\x01\x01" + profile)
        source = jpeg(channels=3)
        for order in (">", "<"):
            image = source[:20] + exif(order) + metadata + source[20:]
            (self.root / "one.jpg").write_bytes(image)
            (self.root / "two.jpg").write_bytes(progressive())
            self.render('#text(weight:600)[A] $x^2$\n'
                        '#image("one.jpg") #image("two.jpg") #image("one.jpg")')
            pdf = self.pdf.read_bytes()
            self.assertEqual(pdf.count(b"/ColorSpace [/ICCBased "), 1)
            self.assertEqual(pdf.count(b"/DefaultGray [/ICCBased "), 1)
            self.assertNotIn(b"/DefaultRGB ", pdf)
            self.assertEqual(pdf.count(profile), 2)  # original JPEG and the profile object
            self.assertEqual(pdf.count(b"/DCTDecode"), 2)
            self.assertEqual(pdf.count(image), 1)
            self.assertEqual(pdf.count(progressive()), 1)
            svg = ET.parse(self.svg).getroot()
            images = svg.findall("{http://www.w3.org/2000/svg}image")
            self.assertEqual([base64.b64decode(i.get("href").split(",")[1]) for i in images],
                             [image, progressive(), image])
            if fitz:
                with fitz.open(self.pdf) as doc:
                    self.assertFalse(doc.is_repaired)
                    self.assertEqual([x[5] for x in doc[0].get_images()], ["ICCBased", "DeviceGray"])

    def test_exif_pixels_and_empty_iptc(self):
        source = jpeg(channels=3)
        for order, short, digest in ((">", False, True), ("<", True, False)):
            data = source[:20] + exif_pixels(order, short=short) + empty_iptc(digest) + source[20:]
            (self.root / "x.jpg").write_bytes(data)
            self.render('#image("x.jpg")')
            self.assertIn(data, self.pdf.read_bytes())
            self.assertIn(base64.b64encode(data), self.svg.read_bytes())
        sub = exif_pixels()
        iptc = empty_iptc()
        wrong_next = sub[:-1] + b"\1"
        wrong_offset = sub.replace(struct.pack(">I", 26), struct.pack(">I", 27))
        wrong_tag = sub.replace(b"\xa0\x03", b"\xa0\x02")
        icc = segment(0xe2, b"ICC_PROFILE\0\x01\x01" + matrix_profile())
        self.pdf.write_bytes(b"pdf")
        self.svg.write_bytes(b"svg")
        for i, extra in enumerate((exif_pixels(width=9), exif_pixels(height=7), exif_pixels(color=0xffff),
                                   wrong_next, wrong_offset, wrong_tag, sub + icc, iptc + iptc,
                                   iptc[:-1] + b"\0", iptc.replace(b"\x04\x04", b"\x04\x05"),
                                   segment(0xed, iptc[4:-1]), segment(0xed, b""), segment(0xe1, sub[4:-1]))):
            with self.subTest(case=i):
                (self.root / "x.jpg").write_bytes(source[:20] + extra + source[20:])
                self.render('#image("x.jpg")', status=1)
                self.assertEqual(self.pdf.read_bytes(), b"pdf")
                self.assertEqual(self.svg.read_bytes(), b"svg")
        source = jpeg()
        (self.root / "x.jpg").write_bytes(source[:20] + sub + source[20:])
        self.render('#image("x.jpg")', status=1)

    def test_jpeg_short_codes_stop_at_block_and_scan_boundaries(self):
        path = self.root / "x.jpg"
        for data in (grouped_ac(1, 63), grouped_ac(3, 21), grouped_ac(2, 30, True),
                     jpeg(3072, 2048, channels=3, sampling=0x22, length=2)):
            self.assertGreater(len(data), 65536)
            path.write_bytes(data)
            self.render('#image("x.jpg", width: 20pt)')
            self.assertIn(data, self.pdf.read_bytes())
            for bad in (data[:-3] + b"\xff\xd9", data[:-2] + b"\0\xff\xd9"):
                path.write_bytes(bad)
                self.render('#image("x.jpg", width: 20pt)', status=1)
        path.write_bytes(grouped_ac(3, 22, True))  # 66 coefficients before EOB
        self.render('#image("x.jpg", width: 20pt)', status=1)

    def test_jpeg_chroma_selectors_and_restart_intervals(self):
        for data in (progressive_rgb(), restarted()):
            (self.root / "x.jpg").write_bytes(data)
            self.render('#image("x.jpg")')
            self.assertIn(data, self.pdf.read_bytes())
        data = restarted()
        dri = segment(0xdd, b"\0\2")
        cases = [
            progressive_rgb(luma=0x11), progressive_rgb(chroma=0x12),
            progressive_rgb(omit=1), progressive_rgb(omit=17),
            data.replace(dri, b""), data.replace(dri, dri + dri),
            data.replace(dri, segment(0xdd, b"\0\0")),
            data.replace(dri, segment(0xdd, b"\0\3")),
            data.replace(b"\xff\xd0", b"\xff\xd3", 1),
            data.replace(b"\xff\xd3", b"", 1),
            data.replace(b"\x0f\xff\xd4", b"\x0e\xff\xd4"),  # non-one padding
            data[:-2] + b"\xff\xd2\xff\xd9",  # extra restart after final MCU
            progressive_rgb().replace(b"\xff\xda", dri + b"\xff\xda", 1),
        ]
        self.pdf.write_bytes(b"pdf")
        self.svg.write_bytes(b"svg")
        for i, bad in enumerate(cases):
            with self.subTest(case=i):
                (self.root / "x.jpg").write_bytes(bad)
                self.render('#image("x.jpg")', status=1)
                self.assertEqual(self.pdf.read_bytes(), b"pdf")
                self.assertEqual(self.svg.read_bytes(), b"svg")

    def test_adobe_jpeg_metadata(self):
        data = jpeg(100, 50, channels=3, dpi=300)
        density, xmp, transform = adobe_metadata()
        photo = self.root / "x.jpg"
        for extra in (density, xmp, transform, density + xmp + transform,
                      transform.replace(b"\xc0", b"\0")):
            source = data[:20] + extra + data[20:]
            photo.write_bytes(source)
            self.render('#image("x.jpg")')
            self.assertIn(b"24 0 0 12 10 58 cm /I1 Do", self.pdf.read_bytes())
            self.assertEqual(self.pdf.read_bytes().count(source), 1)
            image = ET.parse(self.svg).getroot().find("{http://www.w3.org/2000/svg}image")
            self.assertEqual(base64.b64decode(image.get("href").split(",")[1]), source)
        invalid = [
            density + density, density + empty_iptc(), adobe_metadata(72)[0],
            density[:-1] + b"\2", density[:-7] + b"\1" + density[-6:],
            transform * 2, transform[:-1] + b"\0", transform[:-1] + b"\2",
            transform.replace(b"\xc0", b"\x04"), transform.replace(b"Adobe", b"adobe"),
            xmp * 2, xmp + exif(resolution=300), xmp.replace(b"&amp;", b"&bad;"),
            xmp.replace(b"CreatorTool", b"Orientation"), xmp.replace(b"demo", b"\0emo"),
            xmp.replace(b"</rdf:Alt>", b"</rdf:RDF>"), xmp.replace(b"xpacket", b"!ENTITY"),
            xmp.replace(b"1.0/", b"9.0/"),
            segment(0xe1, xmp[4:-10]), segment(0xe1, xmp[4:xmp.index(b"</rdf:Alt>")]),
        ]
        for i, extra in enumerate(invalid):
            with self.subTest(case=i):
                photo.write_bytes(data[:20] + extra + data[20:])
                self.render('#image("x.jpg")', status=1)
        gray = jpeg(dpi=300)
        photo.write_bytes(gray[:20] + transform + gray[20:])
        self.render('#image("x.jpg")', status=1)

    def test_unsupported_jpeg_metadata_and_scan_order(self):
        source = jpeg(channels=3)
        profile = matrix_profile()
        prefix = b"ICC_PROFILE\0\x01\x01"
        icc = segment(0xe2, prefix + profile)
        data = progressive()
        last = data.rindex(b"\xff\xda")
        invalid = [
            source[:20] + extra + source[20:] for extra in (
                exif(orientation=6), exif(resolution=144), exif() * 2, exif()[:-1],
                icc * 2, segment(0xe2, prefix[:-1] + b"\x02" + profile),
                segment(0xe2, prefix + profile.replace(b"RGB ", b"CMYK")),
                segment(0xe2, prefix + profile[:-6]),
                segment(0xe2, prefix + profile.replace(b"gTRC", b"rTRC")),
                segment(0xe2, prefix + profile[:136] + bytes(4) + profile[140:]),
            )
        ]
        invalid.extend([
            data[:last] + data[-2:],  # missing refinement
            data[:last] + data[last:-2] + data[last:],  # duplicate refinement
            data[:last + 7] + b"\0" + data[last + 8:],  # mixed DC and AC
            data[:last + 9] + b"\x20" + data[last + 10:],  # wrong precision
            data[:-3] + b"\x4f" + data[-2:],  # EOB run beyond scan
            data[:-3] + b"\x2e" + data[-2:],  # padding bit
            data[:-3] + data[-2:],
        ])
        self.pdf.write_bytes(b"pdf")
        self.svg.write_bytes(b"svg")
        for i, bad in enumerate(invalid):
            with self.subTest(case=i):
                (self.root / "x.jpg").write_bytes(bad)
                self.render('#image("x.jpg")', status=1)
                self.assertEqual(self.pdf.read_bytes(), b"pdf")
                self.assertEqual(self.svg.read_bytes(), b"svg")

    def test_invalid_jpeg_preserves_outputs(self):
        self.pdf.write_bytes(b"pdf")
        self.svg.write_bytes(b"svg")
        path = self.root / "image.jpg"
        data = jpeg()
        for source in (
            png(), data[:-1], data + b"x", data[:-3] + b"\xff\xd9", jpeg(w=0),
            jpeg(w=8193), jpeg(w=8192, h=2049, stream=b""), jpeg(dpi=0), jpeg(units=3),
            data[:14] + b"\x00\x24" + data[16:],
            jpeg(channels=2), jpeg(sampling=0x22), jpeg(dc=12), jpeg(ac=0x10),
            jpeg(ac=0xf0, stream=b"\x07"), jpeg(dc=11, stream=b"\x7f\xf7"),
            jpeg(stream=b"\x3e"), jpeg(stream=b"\x3f\x00"), jpeg(stream=b"\xff\xd1"),
            data.replace(b"\xff\xc0", b"\xff\xc2"),  # sequential scan in a progressive frame
            data.replace(b"\xff\xc4\x00\x26\x00\x01", b"\xff\xc4\x00\x26\x00\x02"),
            data[:20] + segment(0xe1, b"Exif\0\0") + data[20:],
            data[:20] + segment(0xe2, b"ICC_PROFILE\0") + data[20:],
            data[:20] + segment(0xdd, b"\0\x01") + data[20:],
        ):
            with self.subTest(header=source[:36]):
                path.write_bytes(source)
                self.render('Before#image("image.jpg")after.', status=1)
        self.assertEqual(self.pdf.read_bytes(), b"pdf")
        self.assertEqual(self.svg.read_bytes(), b"svg")

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_jpeg_sampling_and_long_codes_match_typst(self):
        cases = ((1, 0x11, 16, 0), (3, 0x11, 1, 1), (3, 0x21, 1, 2), (3, 0x22, 1, 1))
        fixtures = [(case, jpeg(17, 9, case[0], case[1], length=case[2], units=case[3])) for case in cases]
        image = jpeg(channels=3)
        metadata = exif() + segment(0xe2, b"ICC_PROFILE\0\x01\x01" + matrix_profile())
        fixtures.extend([("refined", progressive()), ("profile", image[:20] + metadata + image[20:])])
        fixtures.append(("exif-pixels", image[:20] + exif_pixels() + empty_iptc() + image[20:]))
        fixtures.extend([("paired-chroma", progressive_rgb()), ("restart", restarted())])
        image = jpeg(100, 50, channels=3, dpi=300)
        fixtures.append(("adobe", image[:20] + b"".join(adobe_metadata()) + image[20:]))
        for name, data in fixtures:
            with self.subTest(case=name):
                (self.root / "x.jpg").write_bytes(data)
                self.render('Before#image("x.jpg")after.')
                reference = self.root / "ref.pdf"
                subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, reference],
                               env=self.env, timeout=20, check=True, capture_output=True)
                with fitz.open(reference) as expected, fitz.open(self.pdf) as actual:
                    self.assertEqual(len(expected), len(actual))
                    for x, y in zip(expected, actual):
                        self.assertEqual(x.get_pixmap(dpi=144).samples, y.get_pixmap(dpi=144).samples)

    @unittest.skipUnless(TYPST, "requires Typst")
    def test_jpeg_metadata_retries_the_entire_document(self):
        source = jpeg()
        annotated = source[:20] + segment(0xfe, b"comment") + source[20:]
        (self.root / "image.jpg").write_bytes(annotated)
        self.render('Before#image("image.jpg")after.', status=1)
        env = dict(self.env, TYPRST_TYPST=str(Path(TYPST).resolve()),
                   TYPST_IGNORE_SYSTEM_FONTS="true", SOURCE_DATE_EPOCH="1700000000")
        result = subprocess.run([BINARY, "build", self.src, "--engine", "auto", "--timing", "-o", self.pdf],
                                env=env, timeout=20, check=True, capture_output=True)
        self.assertIn(b"engine=typst", result.stderr)
        reference = self.root / "ref.pdf"
        subprocess.run([TYPST, "compile", self.src, reference], env=env, timeout=20, check=True, capture_output=True)
        self.assertEqual(self.pdf.read_bytes(), reference.read_bytes())

    def test_repeated_paths_are_relative_to_their_own_source(self):
        child = self.root / "chapter"
        child.mkdir()
        (child / "part.typ").write_text('#image("plot.png")\n#image("plot.png")\n'
                                        '#image("../plot.png")', encoding="utf-8")
        gray = png(zlib.compress(b"\0\x00\xff"), w=2, h=1, color=0)
        (child / "plot.png").write_bytes(gray)
        body = '#image("plot.png")\n#include "chapter/part.typ"\n#image("plot.png")'
        self.render(body)
        self.assertEqual(self.pdf.read_bytes().count(b"/Subtype /Image"), 2)
        images = ET.parse(self.svg).getroot().findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual([base64.b64decode(im.get("href").split(",", 1)[1]) for im in images],
                         [png(), gray, gray, png(), png()])

    def test_many_image_sources_and_repeated_child(self):
        body = '#set page(width:120pt,height:330pt,margin:10pt)\n#set block(spacing:1pt)\n'
        data = [png(zlib.compress(bytes((0, i))), w=1, h=1, color=0) for i in range(17)]
        for i in range(16):
            (self.root / f"i{i}.png").write_bytes(data[i])
            body += f'#image("i{i}.png", width:5pt)\n'
        child = self.root / "child"
        child.mkdir()
        (child / "i15.png").write_bytes(data[16])
        (child / "part.typ").write_text('#image("i15.png",width:5pt)\n' * 2, encoding="utf-8")
        body += '#include "child/part.typ"\n#image("i15.png",width:5pt)\n#image("i1.png",width:5pt)'
        self.render(body)
        self.assertEqual(self.pdf.read_bytes().count(b"/Subtype /Image"), 17)
        images = ET.parse(self.svg).getroot().findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual([base64.b64decode(im.get("href").split(",", 1)[1]) for im in images],
                         data + [data[16], data[15], data[1]])

    def test_repeated_placements_still_count_towards_expansion_limit(self):
        stream = zlib.compress(bytes((512 * 3 + 1) * 256), level=0)
        self.fig.write_bytes(png(stream, w=512, h=256))
        self.render('#image("plot.png",width:24pt)\n' * 45, status=1)
        self.assertFalse(self.pdf.exists())
        self.assertFalse(self.svg.exists())

    def test_relative_paths_and_grayscale(self):
        child = self.root / "chapter"
        child.mkdir()
        (child / "chapter.typ").write_text('#image("gray.png")', encoding="utf-8")
        gray = png(zlib.compress(b"\0\x00\xff"), w=2, h=1, color=0)
        (child / "gray.png").write_bytes(gray)
        self.render('#include "chapter/chapter.typ"')
        self.assertIn(b"/ColorSpace /DeviceGray", self.pdf.read_bytes())

    def test_invalid_and_unsupported_inputs_preserve_outputs(self):
        self.pdf.write_bytes(b"pdf")
        self.svg.write_bytes(b"svg")
        for source in (
            b"bad", png()[:-1], png() + b"junk", png()[:-1] + b"\x00",
            png(w=0), png(w=9000), png(w=8192, h=8192), png(depth=16),
            png(color=6), png(color=4), png(color=3), png(interlace=1),
            png(zlib.compress(b"\x05" + bytes(4)), w=1, h=1, color=6),
            png(zlib.compress(bytes(4)), w=1, h=1, color=4),
            png(extra=chunk(b"tRNS", bytes(6))), png(extra=chunk(b"eXIf", b"")),
            png(extra=chunk(b"pHYs", bytes(9))), png(extra=chunk(b"iCCP", b"")),
            png(STREAM + b"trailing"), png(STREAM[:-1] + bytes([STREAM[-1] ^ 1])),
            png(zlib.compress(RAW[:-1])), png(zlib.compress(RAW + b"x")),
            png(zlib.compress(b"\x05" + RAW[1:])),
        ):
            with self.subTest(header=source[:36]):
                self.fig.write_bytes(source)
                self.render(status=1)
        self.fig.write_bytes(png())
        for body in ('#image("../plot.png")', '#image("missing.png")', '#image("plot.png", width:0pt)',
                     '#image("plot.png", alt:false)', '#image("plot.png", height:150pt)'):
            self.render(body, status=1)
        self.render(status=2, output=self.fig)
        self.assertEqual(self.fig.read_bytes(), png())
        self.assertEqual(self.pdf.read_bytes(), b"pdf")
        self.assertEqual(self.svg.read_bytes(), b"svg")

    def test_image_wrapping_drops_an_explicit_gap(self):
        self.render('Before #v(44pt) #image("plot.png", width:60pt) after')
        svg = ET.parse(self.svg).getroot()
        self.assertEqual(svg.get("viewBox"), "0 0 120 170")
        image = svg.find("{http://www.w3.org/2000/svg}image")
        self.assertEqual(image.get("y"), "100")
        self.render('#v(44pt) #image("plot.png", width:60pt)', status=1)

    def test_path_aliases_and_nonregular_files(self):
        try:
            (self.root / "link.png").symlink_to(self.fig)
            os.link(self.fig, self.svg)
        except (NotImplementedError, OSError):
            self.skipTest("creation of symbolic and hard links unavailable")
        self.render(status=2)
        self.assertEqual(self.fig.read_bytes(), png())
        self.svg.unlink()
        self.render('#image("link.png")', status=1)
        if hasattr(os, "mkfifo"):
            os.mkfifo(self.root / "pipe.png")
            self.render('#image("pipe.png")', status=1)

    def test_percentages_use_the_content_area(self):
        self.render('#align(right)[#image("plot.png", width:50%)]\n'
                    '#pagebreak()\n#image("plot.png", height:20%)')
        svg = ET.parse(self.svg).getroot()
        images = svg.findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual([(e.get("width"), e.get("height")) for e in images],
                         [("50", "25"), ("24", "12")])
        self.assertEqual(images[0].get("x"), "60")

    @unittest.skipUnless(TYPST and fitz, "requires Typst and PyMuPDF")
    def test_block_position_and_raster_match_typst(self):
        density = chunk(b"pHYs", struct.pack(">IIB", 5669, 5669, 1))
        self.fig.write_bytes(png(extra=density))
        self.render('Before#image("plot.png")after.\n\n#image("plot.png", width:100pt)')
        reference = self.root / "ref.pdf"
        subprocess.run([TYPST, "compile", "--ignore-system-fonts", self.src, reference],
                       env=self.env, timeout=20, check=True, capture_output=True)
        with fitz.open(reference) as expected, fitz.open(self.pdf) as actual:
            self.assertEqual(len(expected), len(actual))
            for x, y in zip(expected, actual):
                self.assertEqual(x.get_pixmap(dpi=144).samples, y.get_pixmap(dpi=144).samples)


if __name__ == "__main__":
    unittest.main()
