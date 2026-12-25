"""Writes the corpus for `oracle` (u32-length-prefixed UTF-8 strings).

uv run --no-project python -I corpus.py VENDOR TYPST_TESTS DUMP OUT
"""
import json, random, re, struct, sys
from pathlib import Path

vendor, suite, dump, out = map(Path, sys.argv[1:5])
rnd = random.Random(15)
res = []
stats = {}


def add(kind, items):
    items = [x for x in items if x]
    stats[kind] = len(items)
    res.extend(items)


td = vendor / "icu_segmenter/tests/testdata"
for f in sorted(td.glob("*Test.txt")):
    items = []
    for line in f.read_text(encoding="utf-8").splitlines():
        line = line.split("#")[0]
        cps = [int(x, 16) for x in re.findall(r"[0-9A-Fa-f]{4,6}", line)]
        items.append("".join(map(chr, (c for c in cps if not 0xD800 <= c < 0xE000))))
    add(f.name, items)


def strings(x):
    if isinstance(x, str): yield x
    elif isinstance(x, dict):
        for v in x.values(): yield from strings(v)
    elif isinstance(x, list):
        for v in x: yield from strings(v)


for f in sorted(td.glob("*.json")):
    add(f.name, sorted(set(strings(json.loads(f.read_text(encoding="utf-8"))))))
files = [p.read_text(encoding="utf-8") for p in sorted(suite.rglob("*.typ"))]
add("typst suite files", files)
paras = sorted({p for t in files for p in t.split("\n\n")})
add("typst suite paragraphs", [p for p in paras if not p.isascii()] + [p for p in paras if p.isascii()][::4])
chars = [c for c in range(0x110000) if not 0xD800 <= c < 0xE000]
used = [c for c in chars if c < 0x20000 or 0xE0000 <= c < 0xE0200]
add("all code points in runs of 64", ["".join(map(chr, chars[i:i + 64])) for i in range(0, len(chars), 64)])
add("shuffled assigned planes", ["".join(map(chr, rnd.choices(used, k=24))) for _ in range(6000)])

pool = {}
for name in ["bidi", "gcb", "wb", "lb", "segflags", "ccc", "seg"]:
    data = (dump / f"{name}.bin").read_bytes()
    by = {}
    for c in chars:
        by.setdefault(data[c], []).append(c)
    pool[name] = [rnd.sample(v, min(len(v), 12)) for v in by.values()]
for name, sets in pool.items():
    items = []
    for _ in range(8000):
        few = rnd.sample(sets, min(len(sets), rnd.choice([2, 3, 5, 60])))
        items.append("".join(chr(rnd.choice(rnd.choice(few))) for _ in range(rnd.randint(1, 24))))
    add(f"random by {name}", items)
ranges = [(0xE01, 0xE5B), (0xE81, 0xEDF), (0x1780, 0x17F9), (0x1000, 0x109F), (0xAA60, 0xAA7F), (0x19E0, 0x19FF), (0x1A20, 0x1AAD)]
add("random South East Asian", ["".join(
    "".join(chr(rnd.randint(*r)) for _ in range(rnd.randint(1, 40))) + rnd.choice(["", " ", "a", "\u200b", "\u0301"])
    for r in rnd.choices(ranges, k=rnd.randint(1, 4))) for _ in range(3000)])
alpha = ["abcdefghijklmnopqrstuvwxyz", "aeioubcdlmnprstv", "aeiouäöüßåæøéèêëïîôûçñœ" + "bcdfghklmnprstvz" * 2,
         "aeiouyáéíóúůýěščřžťďňąęłńśźżőűğışţăâîșțāēīūģķļņõþð" + "bcdfghjklmnprstvz" * 2,
         "абвгдежзийклмнопрстуфхцчшщъыьэюяіїєґўё" + "аеиоу" * 4, "αβγδεζηθικλμνξοπρστυφχψωςάέήίόύώϊϋΐΰ" + "αειου" * 4,
         "აბგდევზთიკლმნოპჟრსტუფქღყშჩცძწჭხჯჰ" + "აეიოუ" * 3]
words = []
for a in alpha:
    for _ in range(2500):
        w = "".join(rnd.choices(a, k=rnd.randint(1, 22)))
        words.append(rnd.choice([w, w, w.capitalize(), w.upper()]))
d = Path("/usr/share/dict/words")
if d.exists(): words += d.read_text().split()[::12]
rnd.shuffle(words)
stats["random and dictionary words"] = len(words)
res += [" ".join(words[i:i + 12]) for i in range(0, len(words), 12)]
with open(out, "wb") as o:
    for s in res:
        b = s.encode()
        o.write(struct.pack("<I", len(b)) + b)
for k, v in stats.items(): print(f"{v:7} {k}")
print(len(res), "strings", out.stat().st_size, "bytes")
