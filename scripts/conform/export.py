"""Exported files: our PDF, SVG and PNG against those of the official crates, for typst's own test suite.

    uv run --no-project python -I scripts/conform/export.py ENGINE [--filter RE] [--limit N] [--every K] [--json FILE]
    ... export.py ENGINE --show NAME        first differences of one case; the files stay in WORK/export/{ref,got}

PDF: every object with its streams inflated, compared as text (document ids, dates, font subset tags and the place of
/Filter in a dictionary and the notation of strings aside). SVG: as text. PNG: decoded pixels as RGBA; "close" means no channel differs by more than 2.
"""

import argparse
import json
import re
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import common
import suite

OBJ = re.compile(rb"(?:^|\n)(\d+) 0 obj\b(.*?)\nendobj", re.S)
VOLATILE = re.compile(rb"/ID ?\[.*?\]|\(D:\d+[^)]*\)|<stEvt:instanceID>.*?</|<xmp(?:MM)?:(?:InstanceID|DocumentID|ModifyDate|CreateDate|MetadataDate)>.*?</|uuid:[-0-9a-f]+|\b[A-Z]{6}(?=\+)|(?:Instance|Document)ID=\"[^\"]*\"", re.S)


LITERAL = re.compile(rb"\((?:[^()\\]|\\.)*\)", re.S)
ESCAPE = re.compile(rb"\\([0-7]{1,3}|.)", re.S)
NAMED = {b"n": b"\n", b"r": b"\r", b"t": b"\t", b"b": b"\b", b"f": b"\f"}


def as_hex(m):
    """(\\000\\001) and <0001> are the same string."""
    raw = ESCAPE.sub(lambda e: bytes([int(e[1], 8) & 255]) if e[1][:1].isdigit() else NAMED.get(e[1], e[1]), m[0][1:-1])
    return b"<" + raw.hex().upper().encode() + b">"


def pdf_objects(data):
    out = {}
    for m in OBJ.finditer(data):
        body = m[2]
        k = body.find(b"stream")
        if k >= 0 and b"endstream" in body:
            head, raw = body[:k], body[k + 6:body.rfind(b"endstream")].lstrip(b"\r\n")
            head = re.sub(rb"/Length \d+", b"", head)
            packed = b"/FlateDecode" in head
            if b"/ASCIIHexDecode" in head:  # --pretty
                raw = bytes.fromhex(re.sub(rb"[\s>]", b"", raw).decode())
                head = re.sub(rb"/Filter \[/ASCIIHexDecode ?(?:/FlateDecode)?\]|/Filter ?/ASCIIHexDecode", b"", head)
                head = b"\n".join(x for x in head.split(b"\n") if x.strip())
            head = re.sub(rb"/Filter/(?:FlateDecode|DCTDecode)", b"", head)
            if packed:
                try:
                    raw = zlib.decompressobj().decompress(raw)
                except zlib.error:
                    raw = b"<bad stream>" + raw
            body = head + b"stream\n" + raw
        body = VOLATILE.sub(b"", body)
        if b"/Image" not in body[:200] and b"/ICC" not in body[:200]:
            body = re.sub(rb"\b0\.0\b", b"0", LITERAL.sub(as_hex, body))
        out[int(m[1])] = body
    return out


def png_pixels(data):
    pos, idat = 8, b""
    while pos < len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        part = data[pos + 8:pos + 8 + n]
        if kind == b"IHDR":
            w, h, depth, color = struct.unpack(">IIBB", part[:10])
        elif kind == b"IDAT":
            idat += part
        pos += 12 + n
    bpp = {0: 1, 2: 3, 4: 2, 6: 4}[color] * depth // 8
    raw, stride, rows, prev = zlib.decompress(idat), w * bpp, [], bytearray(w * bpp)
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        if f == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 255
        elif f == 2:
            line = bytearray((a + b) & 255 for a, b in zip(line, prev))
        elif f == 3:
            for i in range(stride):
                line[i] = (line[i] + ((line[i - bpp] if i >= bpp else 0) + prev[i]) // 2) & 255
        elif f == 4:
            for i in range(stride):
                a, b, c = (line[i - bpp] if i >= bpp else 0), prev[i], (prev[i - bpp] if i >= bpp else 0)
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line))
        prev = line
    data = b"".join(rows)
    if depth == 8 and color != 6:  # to RGBA: opaque images may leave out the alpha channel
        n, out = w * h, bytearray(b"\xff" * (4 * w * h))
        for i in range(3):
            out[i::4] = data[(i if color == 2 else 0)::bpp]
        if color == 4:
            out[3::4] = data[1::2]
        data = bytes(out)
    return (w, h), data


def first_diff(a, b, around=70):
    k = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
    lo = max(0, k - around)
    return f"- {a[lo:k + around]!r}\n     + {b[lo:k + around]!r}"


def compare(path, ref, got):
    if not got.exists():
        return "missing", ""
    a, b = ref.read_bytes(), got.read_bytes()
    if a == b:
        return "same", ""
    if path.endswith(".png"):
        (ha, pa), (hb, pb) = png_pixels(a), png_pixels(b)
        if ha != hb:
            return "size", f"{ha} {hb}"
        if pa == pb:
            return "same", ""
        worst = max(abs(x - y) for x, y in zip(pa, pb))
        n = sum(x != y for x, y in zip(pa, pb))
        return ("close" if worst <= 2 else "pixels"), f"{n} of {len(pa)} values differ, worst by {worst}"
    if path.endswith(".pdf"):
        oa, ob = pdf_objects(a), pdf_objects(b)
        if oa == ob:
            return "same", ""
        bad = [k for k in sorted(set(oa) | set(ob)) if oa.get(k) != ob.get(k)]
        k = bad[0]
        return "objects", f"{len(bad)} of {len(oa)} objects differ, first {k}:\n     " + first_diff(oa.get(k, b""), ob.get(k, b""))
    return "text", first_diff(a.decode("utf-8", "replace"), b.decode("utf-8", "replace"))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("engine")
    ap.add_argument("--filter")
    ap.add_argument("--every", type=int, default=1, help="only every K-th case")
    ap.add_argument("--limit", type=int, default=20, help="listed differences")
    ap.add_argument("--kind", choices=["pdf", "svg", "png"])
    ap.add_argument("--shards", type=int, default=5)
    ap.add_argument("--json")
    ap.add_argument("--out", default=str(common.WORK / "export/got"))
    ap.add_argument("--show")
    args = ap.parse_args()
    cases = [c for c in suite.cases() if c["target"] == "paged"]
    want = re.compile(f"^{re.escape(args.show)}$" if args.show else args.filter or "")
    cases = [c for c in cases if want.search(c["name"]) or (not args.show and want.search(c.get("main", "")))][::args.every]
    ref, got = common.WORK / "export/ref", Path(args.out)
    ref.mkdir(parents=True, exist_ok=True)
    shutil.rmtree(got, ignore_errors=True)
    got.mkdir(parents=True)
    todo = [c for c in cases if not (ref / f"{c['name']}.done").exists()]
    if todo:
        common.run_engine([str(common.ORACLE), "dump", "--jobs", "4", "--export", str(ref)], todo, ref, 1, 120, label="oracle")
        for c in todo:
            (ref / f"{c['name']}.done").touch()
    common.run_engine([args.engine, "dump", "--export", str(got)], cases, got, args.shards, 120)
    names = {c["name"] for c in cases}
    tally, report, listed = {}, {}, 0
    for path in sorted(ref.iterdir()):
        if path.suffix not in (".pdf", ".svg", ".png") or (args.kind and path.suffix != "." + args.kind):
            continue
        case = re.sub(r"-\d+$", "", path.stem) if path.suffix == ".png" else path.stem
        if case not in names:
            continue
        status, detail = compare(path.name, path, got / path.name)
        tally.setdefault(path.suffix[1:], {}).setdefault(status, 0)
        tally[path.suffix[1:]][status] += 1
        report[path.name] = [status, detail]
        if status not in ("same", "close") and (listed < args.limit or args.show):
            listed += 1
            print(f"{path.name}  [{status}]  {detail}")
    print()
    for kind, t in tally.items():
        n = sum(t.values())
        ok = t.get("same", 0)
        print(f"{kind}: {ok}/{n} identical ({100 * ok / n:.1f}%)  " + "  ".join(f"{k} {v}" for k, v in sorted(t.items()) if k != "same"))
    if args.json:
        Path(args.json).write_text(json.dumps({"tally": tally, "files": report}, indent=1))


if __name__ == "__main__":
    main()
