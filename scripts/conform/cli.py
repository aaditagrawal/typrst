"""The command line against official Typst: exit code, stdout, stderr, produced files, their contents and modes.

    python -I scripts/conform/cli.py TYPRST TYPST [--filter RE] [--show] [--jobs N] [--no-watch] [--list]

Every command line runs with both programs in the same fresh directory (one after the other), so that paths in messages
are equal. Compared as text: everything except the name of the program, clock times and durations. PDF files are compared
by object (scripts/conform/export.py), PNG files by pixels, recordings of --timings by being valid ones.
"""

import argparse
import concurrent.futures
import hashlib
import json
import os
import pty
import re
import select
import shlex
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import export

EPOCH = "1700000000"


def png(w, h, rgb):
    raw = b"".join(b"\0" + bytes(rgb) * w for _ in range(h))
    part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + part(b"IDAT", zlib.compress(raw)) + part(b"IEND", b""))


FILES = {
    "main.typ": "= Hello\nWorld #sys.inputs.at(\"name\", default: \"none\") <end>\n",
    "pages.typ": "#set page(width: 80pt, height: 60pt)\nOne\n#pagebreak()\nTwo\n#pagebreak()\nThree\n",
    "many.typ": "#set page(width: 40pt, height: 40pt)\n#for i in range(11) [#i #pagebreak()]\nend\n",
    "small.typ": "#set page(width: 50pt, height: 50pt)\nHi\n",
    "err.typ": "Text\n#let f(x) = x + \"a\"\n#f(1)\n",
    "err2.typ": "#let a = \n#(1 + )\n$ x $\n#b\n",
    "warn.typ": "#set text(font: \"Nowhere Sans\")\nText *a**\n",
    "both.typ": "#set text(font: \"Nowhere Sans\")\nText\n#context panic(\"oh\", 1)\n",
    "hint.typ": "#let my-var = 1\n#my-vat\n#(1pt + 1)\n",
    "deps.typ": "#import \"lib/util.typ\": twice\n#twice(read(\"data/a b.txt\"))\n#image(\"pic.png\")\n",
    "lib/util.typ": "#let twice(x) = x + x\n",
    "data/a b.txt": "text",
    "pic.png": png(4, 4, (200, 30, 60)),
    "missing.typ": "#read(\"nothing.txt\")\n",
    "outside.typ": "#read(\"../x.txt\")\n",
    "sub/doc.typ": "#include \"../small.typ\"\n",
    "sub/abs.typ": "#include \"/small.typ\"\n",
    "bad.typ": b"caf\xe9\n",
    "badread.typ": "#read(\"bad.typ\")\n",
    "date.typ": "#set page(width: 200pt, height: 50pt)\n#datetime.today().display() #datetime.today(offset: 5).display()\n",
    "query.typ": "#metadata((a: 1, b: \"x\")) <one>\n#metadata([Text]) <two>\n= Head <h>\n= Second\n#figure([x], caption: [Cap]) <f>\n",
    "html.typ": "= Title\nA *b* _c_ #link(\"https://x.org\")[d]\n- e\n- f\n",
    "bundle.typ": "#document(\"index.html\", title: [A])[= Hi]\n#document(\"deep/b.pdf\", title: [B])[Text]\n#asset(\"c.txt\", \"hello\")\n",
    "pkg.typ": "#import \"@local/thing:1.2.3\": label\n#label\n",
    "nopkg.typ": "#import \"@local/none:1.0.0\": label\n",
    "target.typ": "#context target()\n",
    "empty.typ": "",
    "unicode ü.typ": "Ü\n",
    "tabs.typ": "\tab\t#panic()\n",
    "long.typ": "#let f(n) = if n == 0 { panic(\"deep\") } else { f(n - 1) }\n#f(3)\n",
    "multi.typ": "#rect(\n  width: \"a\",\n  height: 2pt,\n)\n",
    "ref.typ": "@nothing\n",
    "wide.typ": "#let 漢字 = 1\n漢字かな #(漢字 + \"é👩‍👩‍👧\") x\n",
    "trace.typ": "#let g() = {\n  let x = 1\n  panic(\n    \"a\",\n    x,\n  )\n}\n#g()\n",
    "warns.typ": "#set text(font: (\"No A\", \"No B\"))\nA\n#set text(font: \"No C\")\nB __ c\n#text(font: \"No D\")[x]\n",
    "import.typ": "#import \"lib/bad.typ\": *\n",
    "lib/bad.typ": "#let a = 1\n#let b = a.foo\n",
    "cycle.typ": "#import \"cycle.typ\": *\n",
    "loop.typ": "#let s = state(\"a\", 0)\n#context s.update(s.final() + 1)\n#context s.final()\n",
    "rec.typ": "#let f(x) = f(x)\n#f(1)\n",
    "crlf.typ": "Line\r\n#panic(\"x\")\r\n",
    "bom.typ": b"\xef\xbb\xbf#panic()\n",
    "json.typ": "#json(\"bad.json\")\n",
    "bad.json": "{\n \"a\": 1,,\n}\n",
    "yaml.typ": "#yaml(\"bad.yaml\")\n",
    "bad.yaml": "a: [1\nb: 2\n",
    "toml.typ": "#toml(\"bad.toml\")\n",
    "bad.toml": "a = 1\nb = \n",
    "csv.typ": "#csv(\"bad.csv\")\n",
    "bad.csv": "a,b\n1,2,3\n",
    "xml.typ": "#xml(\"bad.xml\")\n",
    "bad.xml": "<a>\n<b></a>",
    "badpic.typ": "#image(\"bad.png\")\n",
    "bad.png": b"\x89PNG\r\n\x1a\nxx",
    "cutpic.typ": "#set page(width: 20pt, height: 20pt)\n#image(\"cut.png\")\n",
    "cut.png": png(4, 4, (200, 30, 60))[:-12],
    "badsvg.typ": "#image(\"bad.svg\")\n",
    "bad.svg": "<svg",
    "dir.typ": "#read(\"data\")\n",
    "line.typ": "x " * 200 + "#panic()" + " y" * 200 + "\n",
    "meta.typ": "#set document(title: [A _b_], author: (\"X\", \"Y\"), keywords: \"k\", date: datetime(year: 2020, month: 1, day: 2))\nHi\n",
    "packages/local/thing/1.2.3/typst.toml": "[package]\nname = \"thing\"\nversion = \"1.2.3\"\nentrypoint = \"lib.typ\"\n\n[template]\npath = \"template\"\nentrypoint = \"main.typ\"\nthumbnail = \"t.png\"\n",
    "packages/local/thing/1.2.3/lib.typ": "#let label = [Label]\n",
    "packages/local/thing/1.2.3/template/main.typ": "#import \"@local/thing:1.2.3\": label\n",
    "packages/local/thing/1.2.3/template/sec/one.typ": "One\n",
    "packages/local/thing/1.1.0/typst.toml": "[package]\nname = \"thing\"\nversion = \"1.1.0\"\nentrypoint = \"lib.typ\"\n",
    "packages/local/thing/1.1.0/lib.typ": "",
    "packages/local/broken/0.1.0/typst.toml": "[package\n",
    "packages/local/wrong/0.1.0/typst.toml": "[package]\nname = \"other\"\nversion = \"0.1.0\"\nentrypoint = \"lib.typ\"\n",
    "packages/local/nodir/0.1.0/typst.toml": "[package]\nname = \"nodir\"\nversion = \"0.1.0\"\nentrypoint = \"lib.typ\"\n[template]\npath = \"gone\"\nentrypoint = \"main.typ\"\n",
}

CASES = []


def case(line, env=None, stdin=None, before=None, tty=False, pipe=None):
    CASES.append((line, env or {}, stdin, before, tty, pipe))


def cases():
    c = case
    # formats and output names
    for f in ["pdf", "png", "svg", "html"]:
        c(f"compile small.typ out.{f}" + (" --features html" if f == "html" else ""))
        c(f"compile small.typ -f {f}" + (" --features html" if f == "html" else ""))
        c(f"c small.typ - --format={f}" + (" --features html" if f == "html" else ""))
        c(f"compile - out.{f}" + (" --features html" if f == "html" else ""), stdin=b"From *stdin*")
    c("compile main.typ")
    c("compile main.typ OUT.PDF")
    c("compile main.typ out.gif")
    c("compile main.typ out")
    c("compile main.typ out -f pdf")
    c("compile main.typ out.svg -f pdf")
    c("compile html.typ out.html --features html --pretty")
    c("compile html.typ out.html")
    c("compile html.typ out.html", env={"TYPST_FEATURES": "html"})
    c("compile html.typ out.html", env={"TYPST_FEATURES": "html,bundle"})
    c("compile html.typ out.html", env={"TYPST_FEATURES": "nonsense"})
    c("compile small.typ out.svg --pretty")
    c("compile small.typ out.pdf --pretty")
    c("compile bundle.typ -f bundle --features bundle,html")
    c("compile bundle.typ out -f bundle --features bundle --features html")
    c("compile bundle.typ out -f bundle")
    c("compile bundle.typ - -f bundle --features bundle,html")
    c("compile bundle.typ out -f bundle --features bundle,html --deps d.json")
    c("compile bundle.typ main.typ -f bundle --features bundle,html")
    c("compile -", stdin=b"x")
    c("compile - -", stdin=b"Hello")
    c("compile - - -f svg", stdin=b"")
    c("compile - - -f svg", stdin=b"\xff\xfe")
    c("compile - - -f svg", stdin=b"#panic()")
    c("compile - out.svg", stdin=b"#include \"small.typ\"")
    # page templates and selections
    for t in ["p{p}.png", "p{0p}.svg", "p{n}.png", "p{p}-of-{t}.svg", "p{t}.svg", "{0p}/x.svg", "plain.png"]:
        c(f"compile pages.typ {t}")
    c("compile many.typ m{0p}-{t}.svg")
    c("compile many.typ m{p}.svg --pages 2,9-")
    c("compile many.typ m{0p}.svg --pages 2-3 --pages 11")
    c("compile many.typ m.svg --pages 7")
    c("compile many.typ m.svg --pages 70")
    c("compile many.typ m{p}.svg --pages 70")
    c("compile many.typ - -f svg --pages 1-2")
    c("compile many.typ - -f png --pages 3")
    c("compile pages.typ --pages 2")
    c("compile pages.typ --pages 2 --no-pdf-tags")
    c("compile pages.typ --pages -2")
    c("compile pages.typ --pages=-2,3")
    for p in ["0", "3-2", "a", "1-2-3", "", "1,,2", "-", " 1 ", "1 - 2"]:
        c(f"compile pages.typ out.pdf --pages={shlex.quote(p)}")
    for p in ["72", "36.5", "0", "-1", "x", "1e2"]:
        c(f"compile small.typ out.png --ppi={p}")
    # roots, inputs
    c("compile sub/doc.typ out.svg")
    c("compile sub/doc.typ out.svg --root .")
    c("compile sub/abs.typ out.svg --root .")
    c("compile sub/abs.typ out.svg", env={"TYPST_ROOT": "."})
    c("compile sub/abs.typ out.svg --root nowhere")
    c("compile main.typ out.svg --root sub")
    c("compile sub/doc.typ --root .")
    c("compile outside.typ")
    c("compile main.typ out.svg --input name=Ann")
    c("compile main.typ out.svg --input name=Ann --input name=Bob --input ' name = C=D '")
    c("compile main.typ --input name")
    c("compile main.typ --input =x")
    c("compile main.typ out.svg --input name=")
    # fonts
    c("compile warn.typ out.svg")
    c("compile warn.typ out.svg --font-path fonts")
    c("compile small.typ out.svg --ignore-embedded-fonts")
    c("compile small.typ out.svg --ignore-embedded-fonts --font-path fonts")
    c("compile small.typ out.svg", env={"TYPST_IGNORE_EMBEDDED_FONTS": "true"})
    c("compile small.typ out.svg", env={"TYPST_IGNORE_EMBEDDED_FONTS": "1"})
    c("compile small.typ out.svg", env={"TYPST_IGNORE_SYSTEM_FONTS": "maybe"})
    c("fonts")
    c("fonts --variants")
    c("fonts --ignore-embedded-fonts")
    c("fonts --ignore-embedded-fonts --variants --font-path fonts")
    c("fonts --font-path nowhere --ignore-embedded-fonts")
    c("fonts --ignore-embedded-fonts", env={"TYPST_FONT_PATHS": "fonts:nowhere"})
    c("fonts extra")
    c("fonts", env={"TYPST_IGNORE_SYSTEM_FONTS": "false"})
    c("fonts --variants", env={"TYPST_IGNORE_SYSTEM_FONTS": "false"})
    # dependencies
    for f in ["json", "zero", "make"]:
        c(f"compile deps.typ out.pdf --deps d.txt --deps-format {f}")
        c(f"compile deps.typ out.pdf --deps - --deps-format {f}")
        c(f"compile err.typ out.pdf --deps d.txt --deps-format {f}")
        c(f"compile sub/doc.typ out.pdf --root . --deps d.txt --deps-format {f}")
        c(f"compile pages.typ p{{p}}.svg --deps d.txt --deps-format {f}")
        c(f"compile deps.typ - --deps d.txt --deps-format {f}")
        c(f"compile - out.pdf --deps d.txt --deps-format {f}", stdin=b"#read(\"data/a b.txt\")")
    c("compile deps.typ --deps d.txt")
    c("compile deps.typ - --deps -")
    c("compile deps.typ --deps nowhere/d.txt")
    c("compile deps.typ --make-deps d.mk")
    c("compile deps.typ --make-deps d.mk --deps e.json")
    c("compile deps.typ 'out dir/a$b#c.pdf' --make-deps d.mk", before="mkdir 'out dir'")
    c("compile missing.typ --deps d.json")
    c("compile pkg.typ --package-path packages --deps d.json")
    c("compile deps.typ --deps-format xml --deps d")
    # timings, timestamps
    c("compile small.typ --timings t.json")
    c("compile small.typ --timings t-{n}.json")
    c("compile err.typ --timings t.json")
    c("compile small.typ --timings nowhere/t.json")
    c("compile date.typ out.svg --creation-timestamp 0")
    c("compile date.typ out.svg --creation-timestamp=-86400")
    c("compile date.typ out.pdf --creation-timestamp 1234567890")
    c("compile date.typ out.svg", env={"SOURCE_DATE_EPOCH": "1600000000"})
    c("compile date.typ out.svg", env={"SOURCE_DATE_EPOCH": "nope"})
    c("compile date.typ out.svg --creation-timestamp 99999999999999999")
    c("compile date.typ out.svg --creation-timestamp x")
    # diagnostics
    for f in ["err", "err2", "warn", "both", "hint", "missing", "bad", "badread", "tabs", "long", "multi", "ref", "outside"]:
        c(f"compile {f}.typ")
        c(f"compile {f}.typ --diagnostic-format short")
        c(f"--color always compile {f}.typ")
    for f in ["wide", "trace", "warns", "import", "cycle", "loop", "rec", "crlf", "bom", "json", "yaml", "toml", "csv", "xml", "badpic", "cutpic", "badsvg", "dir", "line"]:
        c(f"compile {f}.typ out.svg")
        c(f"--color always compile {f}.typ out.pdf")
    c("compile dir.typ", before="chmod 0 data")
    c("compile deps.typ", before="chmod 0 lib")
    c("compile err.typ --diagnostic-format long")
    c("--color never compile err.typ")
    c("--color=sometimes compile err.typ")
    c("compile sub/doc.typ --color always")
    # PDF standards
    for s in ["1.4", "1.5", "1.7", "2.0", "a-1b", "a-2b", "a-2u", "a-3b", "a-4", "ua-1", "a-2a", "x"]:
        c(f"compile main.typ out.pdf --pdf-standard {s}")
    c("compile main.typ --pdf-standard 1.7,a-2b")
    c("compile main.typ --pdf-standard 1.4 --pdf-standard 1.7")
    c("compile main.typ --pdf-standard a-2b,a-3b")
    c("compile main.typ --pdf-standard a-2a --no-pdf-tags")
    c("compile main.typ --pdf-standard ua-1 --pages 1")
    c("compile main.typ --no-pdf-tags")
    c("compile meta.typ --pdf-standard a-3a")
    c("compile meta.typ --pdf-standard ua-1")
    c("compile meta.typ --creation-timestamp 5")
    c("compile main.typ -j 1")
    c("compile main.typ --jobs x")
    # broken inputs and outputs
    c("compile nothing.typ")
    c("compile nothing.typ out.pdf --diagnostic-format short")
    c("compile sub")
    c("compile lib out.pdf")
    c("compile main.typ/x")
    c("compile main.typ/")
    c("compile main.typ out.")
    c("compile small.typ o.tar.svg")
    c("compile small.typ '{x}.svg'")
    c("compile small.typ '{p}{p}.svg'")
    c("compile small.typ '{{p}}.svg'")
    c("compile pages.typ '{t}/{p}.svg'")
    c("compile small.typ -- -x.svg")
    c("compile small.typ out/x.svg", before="touch out")
    c("compile small.typ d/{p}.svg", before="mkdir -m 755 d")
    c("compile small.typ out.svg", before="ln -s out.svg out.svg")
    c("compile loop2.typ", before="ln -s loop2.typ loop2.typ")
    c("compile secret.typ", before="cp main.typ secret.typ; chmod 0 secret.typ")
    c("compile main.typ nowhere/out.pdf")
    c("compile main.typ sub -f pdf")
    c("compile main.typ sub -f svg")
    c("compile small.typ locked/out.png", before="mkdir locked; chmod 555 locked")
    c("compile small.typ out.html --features html", before="touch out.html; chmod 444 out.html")
    c("compile small.typ out.pdf", before="echo old > out.pdf; chmod 640 out.pdf")
    c("compile small.typ out.svg", before="echo old > real.svg; chmod 600 real.svg; ln -s real.svg out.svg")
    c("compile small.typ out.svg", before="ln -s later.svg out.svg")
    c("compile small.typ out.svg", before="umask 077; touch x; ln x out.svg")
    c("compile small.typ /dev/null -f pdf")
    c("compile small.typ /dev/stdout -f svg")
    c("compile 'unicode ü.typ'")
    c("compile 'unicode ü.typ' 'ö {p}.svg'")
    c("compile empty.typ out.svg")
    c("compile ./small.typ ./out.svg --deps d.json")
    c("compile sub/../small.typ sub/../out.svg --deps d.json")
    c("compile link.typ out.svg --deps d.json", before="ln -s small.typ link.typ")
    c("compile -- small.typ out.svg")
    # packages
    c("compile pkg.typ out.svg --package-path packages")
    c("compile pkg.typ out.svg --package-cache-path packages --package-path nowhere")
    c("compile pkg.typ out.svg", env={"TYPST_PACKAGE_PATH": "packages"})
    c("compile pkg.typ out.svg", env={"TYPST_PACKAGE_CACHE_PATH": "packages"})
    c("compile pkg.typ out.svg --package-path nowhere --package-cache-path nowhere")
    c("compile nopkg.typ --package-path packages")
    pk = "--package-path packages --package-cache-path nowhere"
    c(f"init @local/thing:1.2.3 {pk}")
    c(f"init @local/thing {pk}")
    c(f"init @local/thing new {pk}")
    c(f"init @local/thing 'a b/new' {pk}")
    c(f"init @local/thing sub {pk}")
    c(f"init @local/thing {pk}", before="cd packages/local/thing/1.2.3/template; chmod 755 main.typ; chmod 600 sec/one.typ")
    c(f"init @local/thing:1.1.0 {pk}")
    c(f"init @local/thing:9.0.0 {pk}")
    c(f"init @local/none {pk}")
    c(f"init @local/broken:0.1.0 {pk}")
    c(f"init @local/wrong:0.1.0 {pk}")
    c(f"init @local/nodir:0.1.0 {pk}")
    c(f"--color always init @local/thing {pk}")
    for s in ["thing", "@local", "@local/", "@local/thing:1", "@local/thing:a.b.c", "@/x:1.0.0"]:
        c(f"init {s} {pk}")
    c("init")
    # query
    q = "query query.typ"
    for a in ["'<one>'", "heading", "'<one>' --field value", "'<one>' --field value --one", "'<none>'", "'<none>' --one",
              "heading --one", "metadata --field value", "metadata --field value --format yaml", "metadata --format yaml", "metadata --pretty",
              "'heading.where(level: 1)' --field body", "'<one>' --field nothing", "'<two>' --one --field value --pretty", "figure",
              "'1 + '", "'1'", "nothing", "'<f>' --field caption", "'<h>' --format xml", "'selector(heading).or(<f>)' --field func",
              "'<one>' --target html --features html", "'<one>' --target html", "heading --diagnostic-format short", "''", "'\"text\"'"]:
        c(f"{q} {a}")
    c("query err.typ heading")
    c("query warn.typ heading")
    c("query nothing.typ heading")
    c("query - heading", stdin=b"= A")
    c("query main.typ '<end>' --input name=x")
    c("query main.typ")
    # eval
    for e in ["'1 + 2'", "'\"a\" + \"b\"'", "'(a: 1, b: (1.5, none, auto, true))'", "'(a: 1, b: (2, 3))' --pretty", "'(a: (x: 1), b: (2, 3))' --format yaml",
              "'[*b*]'", "'1 +'", "'f(x)'", "'panic(\"x\")'", "''", "'1pt'", "'rgb(\"#fff\")'", "'sys.inputs' --input a=b", "'read(\"data/a b.txt\")'",
              "'read(\"nothing\")'", "'range(20)' --pretty", "'\"multi\\nline: yes\"' --format yaml", "'\"yes\"' --format yaml", "'none'", "'let x = 1'",
              "'let x = 1; x + 1'", "'query(heading).len()' --in query.typ", "'query(heading).first().body' --in query.typ", "'here()' --in query.typ",
              "'counter(page).final()' --in pages.typ", "'target()'", "'target()' --target html --features html", "'1' --in nothing.typ", "'1' --in err.typ",
              "'1 +' --diagnostic-format short", "'datetime.today()' --creation-timestamp 0", "'x' --root nowhere", "'include \"small.typ\"'",
              "'regex(\"a\")'", "'<a>'", "'1e400'", "'float.nan'", "'bytes((1,2))'", "'12345678901234567'", "'0.1 + 0.2'", "'1.0'", "'text(red)[a]'",
              "'(1, 2) + 3'", "'decimal(\"1.50\")'", "'luma(50%)'", "'(x => x)'", "'(a: heading, b: left + top, c: 10%, d: 1fr, e: 2deg, f: 1pt + 2em)'",
              "'((), (:), \"\", none, \"true\", \"1.0\", \"~\", \" a\", \"a: b\", \"- x\", \"#c\", \"null\")' --format yaml", "'(1.0, 1e20, 1e-7, -0.0, float.inf)'",
              "'(1e20, 1e-7, -0.0, float.inf, float.nan)' --format yaml", "'for i in range(3) { i }'", "'break'", "'return 3'", "'assert(false)'", "'1' extra", "-", "'version(1, 2)'", "'left'", "'sys.version'"]:
        c(f"eval {e}")
    c("--color always eval 'f(x)'")
    c("--color always eval '1 + \"a\"'")
    c("eval")
    # info, completions, update, help
    c("info", env={"NO_PROXY": "x", "TYPST_ROOT": "/r"})
    c("info -f json")
    c("info -f yaml", env={"TYPST_ROOT": "yes: no", "TYPST_FONT_PATHS": "a:b"})
    c("info -f json --pretty", env={"TYPST_FONT_PATHS": "a:b", "TYPST_FEATURES": "html"})
    c("info -f yaml --pretty")
    c("info", env={"TYPST_FEATURES": "html,what", "TYPST_IGNORE_SYSTEM_FONTS": "7"})
    c("--color always info")
    c("info -f toml")
    c("info", env={"TYPST_PACKAGE_PATH": "p", "TYPST_PACKAGE_CACHE_PATH": "c", "TYPST_CERT": "cert.pem"})
    for s in ["bash", "elvish", "fish", "powershell", "zsh", "tcsh", ""]:
        c(f"completions {s}")
    for s in ["compile", "watch", "init", "query", "eval", "fonts", "update", "completions", "info", "nothing"]:
        c(f"help {s}")
        if s not in ("compile", "watch", "nothing"):
            c(f"{s} --help")
            c(f"{s} -h")
    c("query --help", env={"COLUMNS": "50"})
    c("query --help", env={"COLUMNS": "200"})
    c("query --help", env={"CLICOLOR_FORCE": "1"})
    # wrong arguments
    for a in ["compile", "compile a b c", "compile main.typ --nothing", "compile main.typ --page 1", "nothing", "compil main.typ", "compile main.typ -f doc",
              "compile main.typ -f", "compile main.typ --format pdf --format png", "compile main.typ -x", "compile main.typ --pretty=yes", "watch",
              "compile main.typ --port 3", "compile ''", "--nothing", "--color", "fonts --variants --variants", "query main.typ a b", "eval 1 --one",
              "compile main.typ --ignore-system-fonts=true", "watch main.typ -", "watch main.typ --deps -", "watch main.typ out.gif", "watch main.typ --port x"]:
        c(a)
    # color on a terminal
    c("compile err.typ", tty=True)
    c("compile both.typ", tty=True)
    c("compile err.typ", tty=True, env={"NO_COLOR": "1"})
    c("compile err.typ", tty=True, env={"TERM": "dumb"})
    c("--color never compile err.typ", tty=True)
    c("compile nothing.typ", tty=True)
    c("compile", tty=True)
    c("query --help", tty=True)
    c("info", tty=True)
    c("compile main.typ --nothing", tty=True, env={"NO_COLOR": "1"})
    c(f"init @local/thing {pk}", tty=True)
    c("nothing", tty=True)
    c("eval '(a: 1)'", tty=True)
    c("fonts --variants", tty=True)
    c("compile err.typ", tty=True, env={"CLICOLOR": "0"})
    # a reader that stops early
    c("compile main.typ -", pipe=0)
    c("compile many.typ - -f svg --pages 1", pipe=10)
    c("eval 'range(200000)'", pipe=100)
    c("eval '1'", pipe=0)
    c("fonts --variants", pipe=0)
    c("completions zsh", pipe=10)
    c("compile deps.typ --deps -", pipe=0)


def some_fonts():
    """Two fonts that are not embedded, from the system."""
    out = []
    for folder in ["/System/Library/Fonts/Supplemental", "/usr/share/fonts", "/usr/local/share/fonts"]:
        out += sorted(p for p in Path(folder).rglob("*.ttf") if p.stat().st_size < 400_000)
    return [p for p in out if " " not in p.name][:2]


def write_files(root, fonts):
    for name, data in FILES.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data if isinstance(data, bytes) else data.encode())
    (root / "fonts").mkdir()
    for f in fonts:
        os.link(f, root / "fonts" / f.name)


def snapshot(root, skip):
    out = {}
    for path in sorted(root.rglob("*")):
        name = str(path.relative_to(root))
        st = path.lstat()
        if name in skip and skip[name] == (st.st_mode, st.st_mtime_ns, st.st_ino):
            continue
        if path.is_symlink():
            out[name] = ("link", os.readlink(path), b"")
        elif path.is_dir():
            out[name] = ("dir", oct(st.st_mode & 0o7777), b"")
        else:
            mode = st.st_mode & 0o7777
            if not mode & 0o400:
                path.chmod(0o600)
            out[name] = ("file", oct(mode), path.read_bytes())
    return out


def run_tty(args, env, cwd):
    """stdin, stdout and stderr are one terminal of 100 columns."""
    import fcntl
    import termios
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 100, 0, 0))
    child = subprocess.Popen(args, env=env, cwd=cwd, stdin=slave, stdout=slave, stderr=slave, start_new_session=True)
    out = b""
    end = time.time() + 20
    while time.time() < end:
        if select.select([master], [], [], 0.05)[0]:
            try:
                part = os.read(master, 65536)
            except OSError:
                break
            if not part:
                break
            out += part
        elif child.poll() is not None and not select.select([master], [], [], 0)[0]:
            break
    os.close(slave) # macOS drops unread output with the last descriptor of the terminal
    os.close(master)
    if child.poll() is None:
        try:
            child.wait(5)
        except subprocess.TimeoutExpired:
            child.kill()
    return child.wait(), re.sub(rb"\r+\n", b"\n", out), b""  # macOS repeats \r when the terminal is full


def run_pipe(args, env, cwd, keep):
    child = subprocess.Popen(args, env=env, cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    out = child.stdout.read(keep) if keep else b""
    child.stdout.close()
    err = child.stderr.read()
    try:
        return child.wait(20), out, err
    except subprocess.TimeoutExpired:
        child.kill()
        return "hangs", out, err


def run(program, one, root, fonts):
    line, env, stdin, before, tty, pipe = one
    root.mkdir()
    write_files(root, fonts)
    if before:
        subprocess.run(["sh", "-c", before], cwd=root, check=True)
    skip = {str(p.relative_to(root)): (p.lstat().st_mode, p.lstat().st_mtime_ns, p.lstat().st_ino) for p in root.rglob("*") if not p.is_dir() or p.is_symlink()}
    full = {"PATH": "/usr/bin:/bin", "HOME": str(root.parent / "home"), "TERM": "xterm-256color", "TYPST_IGNORE_SYSTEM_FONTS": "true",
            "SOURCE_DATE_EPOCH": EPOCH, "TMPDIR": str(root.parent), "TZ": "UTC", "RUST_BACKTRACE": "0", **env}
    args = [program, *shlex.split(line)]
    try:
        if tty:
            code, out, err = run_tty(args, full, root)
        elif pipe is not None:
            code, out, err = run_pipe(args, full, root, pipe)
        else:
            r = subprocess.run(args, env=full, cwd=root, input=stdin or b"", capture_output=True, timeout=20)
            code, out, err = r.returncode, r.stdout, r.stderr
    except subprocess.TimeoutExpired:
        code, out, err = "hangs", b"", b""
    files = snapshot(root, skip)
    subprocess.run(["chmod", "-R", "u+rwX", str(root)], check=True)
    shutil.rmtree(root)
    return code, out, err, files


def same_data(name, a, b):
    """None if equal, else what differs. `name` only helps to describe it."""
    if a == b:
        return None
    if a.startswith(b"<svg") and b.startswith(b"<svg"):
        # The ids of glyphs are hashes of the text size in units of 1/127 pt, which we round at another place.
        for _ in range(2):
            ids = {}
            a, b = re.sub(rb"\bg[0-9A-F]{16,32}\b", lambda m: b"g%d" % ids.setdefault(m[0], len(ids)), a), b
            a, b = b, a
        if a == b:
            return None
    if a.startswith(b"%PDF-") and b.startswith(b"%PDF-"):
        return None if export.pdf_objects(a) == export.pdf_objects(b) and a[:8] == b[:8] else "PDF objects differ"
    if a.startswith(b"\x89PNG") and b.startswith(b"\x89PNG"):
        (x, p), (y, q) = export.png_pixels(a), export.png_pixels(b)
        return None if x == y and all(abs(i - j) <= 2 for i, j in zip(p, q)) else "pixels differ"
    # Dependencies come in the order of a hash table, "arbitrary" by Typst's own documentation.
    if a.startswith(b"{\"inputs\"") and b.startswith(b"{\"inputs\""):
        x, y = json.loads(a), json.loads(b)
        if sorted(x["inputs"]) == sorted(y["inputs"]) and list(x) == list(y) and x["outputs"] == y["outputs"]:
            return None
    if b"\0" in a and sorted(a.split(b"\0")) == sorted(b.split(b"\0")):
        return None
    if re.match(rb"[^\n]*: [^\n]*\n\Z", a) and a.split(b": ")[0] == b.split(b": ")[0] and sorted(re.split(rb"(?<!\\) ", a[:-1])) == sorted(re.split(rb"(?<!\\) ", b[:-1])) and b.endswith(b"\n"):
        return None
    if a.startswith(b"[{\"name\"") or b.startswith(b"[{\"name\""):
        try:
            x, y = json.loads(a), json.loads(b)
        except ValueError:
            return "no valid recording"
        keys = lambda events: {tuple(sorted(e)) for e in events}
        return None if keys(x) == keys(y) and {e["ph"] for e in x} == {e["ph"] for e in y} else "events of another form"
    try:
        x, y = a.decode(), b.decode()
    except UnicodeDecodeError:
        return "bytes differ"
    i = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
    return f"official {x[max(0, i - 60):i + 100]!r}\n      ours     {y[max(0, i - 60):i + 100]!r}"


def text(data, program):
    # We cannot update ourselves and say so.
    data = re.sub(rb'(self-update(?:\x1b\[0m)?"?:? *(?:\x1b\[0m\x1b\[34m)?)(on |off|true|false)', rb"\1?", data)
    data = data.replace(b"self-updating is not enabled for this executable, please update with the package manager or mechanism used for initial installation", b"")
    data = data.replace(str(program).encode(), b"typst").replace(Path(program).name.encode() + b" ", b"typst ")
    return re.sub(rb"\bin \d+(\.\d+)? (ns|\xc2\xb5s|ms|s)\b", b"in TIME", data)


def differences(one, ref, got, programs):
    out = []
    if ref[0] != got[0]:
        out.append(f"exit code: official {ref[0]}, ours {got[0]}")
    # How much a reader sees before it stops is not a property of the program.
    for i, name in [(1, "stdout"), (2, "stderr")]:
        a, b = text(ref[i], programs[0]), text(got[i], programs[1])
        if one[0] == "fonts --variants" and one[1]:
            # We visit directories by name, official Typst in the order of the file system.
            a, b = ["\n".join(sorted(re.sub("[│├└]", " ", x.decode()).splitlines())).encode() for x in (a, b)]
        why = same_data(name, a, b)
        if why:
            out.append(f"{name}: {why}")
    for name in sorted(set(ref[3]) | set(got[3])):
        a, b = ref[3].get(name), got[3].get(name)
        if a is None or b is None:
            out.append(f"{name}: only written by {'us' if a is None else 'official'}")
        elif a[:2] != b[:2]:
            out.append(f"{name}: official {a[:2]}, ours {b[:2]}")
        else:
            why = same_data(name, a[2], b[2])
            if why:
                out.append(f"{name}: {why}")
    return out


# ---------------------------------------------------------------- watch
class Watch:
    """A running `typst watch` whose messages are read as they come."""

    def __init__(self, program, root, *args):
        self.program = program
        env = {"PATH": "/usr/bin:/bin", "HOME": str(root), "TYPST_IGNORE_SYSTEM_FONTS": "true", "SOURCE_DATE_EPOCH": EPOCH, "TMPDIR": str(root.parent), "TZ": "UTC"}
        self.child = subprocess.Popen([program, "watch", *args], cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.text = b""
        self.seen = 0
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for part in iter(lambda: self.child.stderr.read1(65536), b""):
            self.text += part

    def next(self, timeout=8):
        """The messages up to the end of the next compilation, or None."""
        end = time.time() + timeout
        while time.time() < end:
            m = re.compile(rb"compiled (successfully|with warnings|with errors)[^\n]*\n\n").search(self.text, self.seen)
            if m:
                time.sleep(0.03)  # the diagnostics follow
                part = self.text[self.seen:]
                self.seen += len(part)
                return re.sub(rb"/watch\d/", b"/watch/", re.sub(rb"\[\d\d:\d\d:\d\d\]", b"[TIME]", text(part, self.program))).decode()
            if self.child.poll() is not None:
                return f"exit {self.child.returncode}: {self.text[self.seen:].decode()}"
            time.sleep(0.005)
        return None

    def stop(self):
        self.child.send_signal(signal.SIGINT)
        try:
            return self.child.wait(5)
        except subprocess.TimeoutExpired:
            self.child.kill()
            return "ignores SIGINT"


def watch_script(program, root, fonts, rounds):
    """What a user sees while editing: a list of (step, messages, does the output hold what it should)."""
    root.mkdir()
    write_files(root, fonts)
    log = []
    main, lib = root / "live.typ", root / "part.typ"
    main.write_text('#set page(width: 60pt, height: 60pt)\n#import "part.typ": v\n#v #image("pic.png")\n')
    lib.write_text("#let v = 1\n")
    w = Watch(program, root, "live.typ", "live.svg")
    out = root / "live.svg"

    def step(name, action=None):
        if action:
            action()
        log.append((name, w.next(), hashlib.sha256(out.read_bytes()).hexdigest()[:12] if out.exists() else None))

    step("start")
    step("edit an import", lambda: lib.write_text("#let v = 2\n"))
    step("edit the main file", lambda: main.write_text(main.read_text() + "x\n"))
    step("edit an image", lambda: (root / "pic.png").write_bytes(png(3, 3, (0, 0, 255))))
    step("error", lambda: lib.write_text("#let v = \n"))
    step("recovery", lambda: lib.write_text("#let v = 3\n"))
    step("deleted import", lib.unlink)
    step("import again", lambda: lib.write_text("#let v = 4\n"))
    step("deleted main file", main.unlink)
    step("main file again", lambda: main.write_text('#import "part.typ": v\n#set text(font: "Nowhere")\n#v\n'))

    def replace():
        (root / "tmp").write_text("#let v = 5\n")
        os.replace(root / "tmp", lib)
    step("replaced by renaming", replace)
    log.append(("touching something else", (lambda: ((root / "main.typ").write_text("other"), w.next(0.5))[1])(), None))
    log.append(("SIGINT", str(w.stop()), None))

    late = root / "late.typ"
    w = Watch(program, root, "late.typ", "live.svg")
    step("missing input")
    step("input appears", lambda: late.write_text("Now\n"))
    log.append(("SIGINT", str(w.stop()), None))
    shutil.rmtree(root)
    return log


def memory(program, root, fonts, rounds):
    """Resident size in MB after a tenth of the rebuilds and after all."""
    root.mkdir()
    write_files(root, fonts)
    doc = root / "live.typ"
    body = "#set heading(numbering: \"1.\")\n#outline()\n" + "".join(f"= Heading {i}\n#lorem(60)\n$ x^{i} $\n" for i in range(20))
    doc.write_text(body)
    w = Watch(program, root, "live.typ")
    size = lambda: int(subprocess.run(["ps", "-o", "rss=", "-p", str(w.child.pid)], capture_output=True).stdout or 0) / 1024
    w.next()
    first = 0
    for i in range(rounds):
        doc.write_text(body + f"{i}\n")
        if w.next() is None:
            w.stop()
            return first, f"no reaction to edit {i}"
        if i == rounds // 10:
            first = size()
    last = size()
    w.stop()
    shutil.rmtree(root)
    return first, last


def main():
    p = argparse.ArgumentParser()
    p.add_argument("typrst")
    p.add_argument("typst")
    p.add_argument("--filter", default="")
    p.add_argument("--show", action="store_true", help="print the complete output of both programs")
    p.add_argument("--jobs", type=int, default=6)
    p.add_argument("--list", action="store_true")
    p.add_argument("--no-watch", action="store_true")
    p.add_argument("--rebuilds", type=int, default=0, help="also measure the memory of watch over so many rebuilds")
    a = p.parse_args()
    programs = [str(Path(a.typst).resolve()), str(Path(a.typrst).resolve())]
    cases()
    chosen = [c for c in CASES if re.search(a.filter, c[0])]
    if a.list:
        print("\n".join(c[0] for c in chosen))
        return
    start = time.time()
    base = Path(os.path.realpath(tempfile.mkdtemp(prefix="typrst-cli-")))
    copies = []
    for f in some_fonts():
        copies.append(base / f.name)
        shutil.copy(f, copies[-1])

    def compare(k):
        home = base / str(k)
        (home / "home").mkdir(parents=True)
        ref, got = [run(program, chosen[k], home / "w", copies) for program in programs]
        return k, ref, got

    bad = 0
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        for k, ref, got in pool.map(compare, range(len(chosen))):
            found = differences(chosen[k], ref, got, programs)
            line, env, stdin, before, tty, pipe = chosen[k]
            if found:
                bad += 1
                extra = " ".join([*(f"{x}={y}" for x, y in env.items()), *([f"<{stdin!r}"] if stdin is not None else []), *([f"({before})"] if before else []), *(["[tty]"] if tty else []), *([f"[pipe closed after {pipe}]"] if pipe is not None else [])])
                print(f"FAIL {line}  {extra}\n   - " + "\n   - ".join(found))
            if a.show:
                for name, r in [("official", ref), ("ours", got)]:
                    print(f"--- {name}: exit {r[0]}\n{r[1].decode(errors='replace')[:3000]}\n--- stderr\n{r[2].decode(errors='replace')[:3000]}\n--- files {[(n, *f[:2], len(f[2])) for n, f in r[3].items()]}")
    print(f"{len(chosen) - bad} of {len(chosen)} command lines equal, {time.time() - start:.1f} s")
    if not a.no_watch and re.search(a.filter, "watch"):
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            ref, got = pool.map(lambda n: watch_script(programs[n], base / f"watch{n}", copies, 0), range(2))
        for x, y in zip(ref, got):
            if x != y:
                bad += 1
                print(f"FAIL watch: {x[0]}\n--- official {x[2]}\n{x[1]}\n--- ours {y[2]}\n{y[1]}")
        print(f"watch: {sum(x == y for x, y in zip(ref, got))} of {len(ref)} steps equal, {time.time() - start:.1f} s")
    if a.rebuilds:
        first, last = memory(programs[1], base / "memory", copies, a.rebuilds)
        print(f"memory of watch: {first} MB after {a.rebuilds // 10} rebuilds, {last} MB after {a.rebuilds}")
        if isinstance(last, str) or last > first * 1.3:
            bad += 1
    shutil.rmtree(base, ignore_errors=True)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
