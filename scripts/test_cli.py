#!/usr/bin/env python3
"""Command line and engine selection checks. Set TYPRST_BIN and TYPRST_TYPST to override paths."""
import base64
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest
from xml.etree import ElementTree

from oracle import alone, assert_same_pdf

BIN = Path(os.environ.get("TYPRST_BIN", "./typrst")).resolve()
ORACLE = shutil.which(os.environ.get("TYPRST_TYPST", "typst"))
if ORACLE:
    ORACLE = str(Path(ORACLE).resolve())


class CliCase(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="typrst tests ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.input = self.root / "source.typ"
        self.input.write_text("Hello, world!\n", encoding="utf-8")
        self.out = self.root / "out.pdf"
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("TYPST_", "TYPRST_"))}
        self.env.update(
            TYPST_IGNORE_SYSTEM_FONTS="true",
            SOURCE_DATE_EPOCH="1700000000",
            TYPRST_TYPST=str(self.root / "missing typst"),
            TMPDIR=str(self.root),
        )

    def invoke(self, *args, status=0, stdin=None, env=None):
        result = subprocess.run(
            [BIN, *args], capture_output=True, input=stdin, env={**self.env, **(env or {})},
            cwd=self.root, timeout=15,
        )
        self.assertEqual(result.returncode, status, f"{args!r}\n{result.stderr.decode(errors='replace')}")
        self.assertNotIn(b"blood trap:", result.stderr)
        return result

    def script(self, name, src):
        path = self.root / name
        path.write_text(f"#!{sys.executable}\nimport os, sys\n" + src, encoding="utf-8")
        path.chmod(0o700)
        return str(path)


class NativeCli(CliCase):
    def test_native_build_avoids_external_process(self):
        for engine, name in [("native", b"engine=native"), ("auto", b"engine=blood")]:
            with self.subTest(engine=engine):
                result = self.invoke("build", "source.typ", f"--engine={engine}", "--svg", "preview.svg", "--timing",
                                     env=alone(self.env))
                self.assertIn(name, result.stderr)
                data = self.input.with_suffix(".pdf").read_bytes()
                self.assertTrue(data.startswith(b"%PDF-"))
                self.assertTrue(data.rstrip().endswith(b"%%EOF"))
                preview = ElementTree.parse(self.root / "preview.svg").getroot()
                if engine == "native":
                    self.assertIn("Hello, world!", "".join(preview.itertext()))
                else:
                    self.assertEqual(len(preview.findall(".//{http://www.w3.org/2000/svg}use")), len("Hello,world!"))
                stdout = self.invoke("compile", f"--engine={engine}", "source.typ", "-", env=alone(self.env)).stdout
                self.assertEqual(data, stdout)
        result = self.invoke("build", "source.typ", "--timing", env=alone(self.env))
        self.assertIn(b"engine=blood", result.stderr)

    def test_arithmetic_eval_uses_native_engine(self):
        self.input.write_text('#eval("1 + 2")', encoding="utf-8")
        result = self.invoke("build", "source.typ", "--engine=native", "--svg", "answer.svg", "--timing")
        self.assertIn(b"engine=native", result.stderr)
        self.assertIn("3", "".join(ElementTree.parse(self.root / "answer.svg").getroot().itertext()))

    def test_package_overrides_in_native_build_and_bench(self):
        package = self.root / "installed packages" / "preview" / "report" / "1.2.3"
        package.mkdir(parents=True)
        (package / "typst.toml").write_text(
            '[package]\nname="report"\nversion="1.2.3"\nentrypoint="lib.typ"\n', encoding="utf-8")
        (package / "lib.typ").write_text("#let label = [Installed]\n", encoding="utf-8")
        cache = self.root / "cache" / "preview" / "report" / "1.2.3"
        shutil.copytree(package, cache)
        (cache / "lib.typ").write_text("#let label = [Cached]\n", encoding="utf-8")
        self.input.write_text(
            '#set page(header:[#import "@preview/report:1.2.3": label\n#label])\n'
            '#import "@preview/report:1.2.3"\n#report.label', encoding="utf-8")
        env = {"TYPST_PACKAGE_PATH": "missing", "TYPST_PACKAGE_CACHE_PATH": "missing"}
        for root, expected in [("./installed packages", "Installed"), ("missing", "Cached")]:
            flags = ["--engine=native", "--package-path", root, "--package-cache-path=cache"]
            self.invoke("build", "source.typ", "--svg", "preview.svg", *flags, env=env)
            text = "".join(ElementTree.parse(self.root / "preview.svg").getroot().itertext())
            self.assertEqual(text.count(expected), 2)
            info = json.loads(self.invoke("bench", "source.typ", "-n", "2", "--json", *flags, env=env).stdout)
            self.assertEqual(info["pages"], 1)
            self.assertEqual(info["iterations"], 2)

    @unittest.skipUnless(os.name == "posix", "executable test scripts")
    def test_package_fallback_preserves_environment_and_arguments(self):
        compiler = self.script(
            "fallback",
            "import json\n"
            "with open('seen.json', 'w') as f:\n"
            "    json.dump([os.getenv('TYPST_PACKAGE_PATH'), os.getenv('TYPST_PACKAGE_CACHE_PATH'), sys.argv], f)\n"
            "sys.exit(33)\n",
        )
        self.input.write_text('#import "@local/missing:0.1.0"', encoding="utf-8")
        self.invoke("compile", "source.typ", "out.pdf", "--typst", compiler,
                    "--package-path", "custom root", "--package-cache-path=custom cache",
                    env={"TYPST_PACKAGE_PATH": "original"}, status=33)
        root, cache, args = json.loads((self.root / "seen.json").read_text())
        self.assertEqual(root, "original")
        self.assertIsNone(cache)
        self.assertIn("--package-path=custom root", args)
        self.assertIn("--package-cache-path=custom cache", args)

    def test_document_inputs_across_render_scopes(self):
        (self.root / "kit.typ").write_text(
            '#let display() = [#sys.inputs.name]\n#let copy=sys.inputs.name',
            encoding="utf-8")
        self.input.write_text(
            '#import "kit.typ"\n#set page(header:[#sys.inputs.name])\n'
            '#kit.display() #kit.copy #sys.inputs.at("empty",default:"Missing")',
            encoding="utf-8")
        for name in ["Alice", "Bob=Jr", "Zoe"]:
            flags = ["--engine=native", "--input=name=Original", "--input=empty=",
                     "--input", f"\u00a0name\u2002=\u00a0{name}\u00a0"]
            self.invoke("build", "source.typ", "--svg", "preview.svg", *flags)
            text = "".join(ElementTree.parse(self.root / "preview.svg").getroot().itertext())
            self.assertEqual(text.count(name), 3, text)
            self.assertNotIn("Original", text)
            self.assertNotIn("Missing", text)
            info = json.loads(self.invoke("bench", "source.typ", "-n", "2", "--json", *flags).stdout)
            self.assertEqual((info["pages"], info["iterations"]), (1, 2))
        self.invoke("build", "source.typ", "--engine=native", status=1)

    @unittest.skipUnless(os.name == "posix", "executable test scripts")
    def test_document_inputs_survive_fallback(self):
        compiler = self.script(
            "fallback",
            "import json\njson.dump(sys.argv, open('seen.json', 'w'))\nsys.exit(33)\n")
        self.input.write_text('#import "@local/missing:0.1.0"', encoding="utf-8")
        flags = ["--input=  name=Alice ", "--input=name=Bob=Jr", "--input=empty="]
        self.invoke("compile", "source.typ", "out.pdf", "--typst", compiler, *flags, status=33)
        seen = json.loads((self.root / "seen.json").read_text())
        self.assertEqual([arg for arg in seen if arg.startswith("--input=")], flags)

    def test_usage_and_bench(self):
        # typrst's own commands document its options, those of Typst print Typst's help.
        self.assertIn(b"--engine", self.invoke("build", "--help").stdout)
        self.assertIn(b"--pdf-standard", self.invoke("compile", "--help").stdout)
        self.assertIn(b"Blood", self.invoke("--version").stdout)
        self.assertIn(b"Typst", self.invoke("supported").stdout)
        info = json.loads(self.invoke("bench", "source.typ", "-n", "2", "--json").stdout)
        self.assertEqual(info["iterations"], 2)
        self.assertEqual(info["pages"], 1)
        self.assertGreater(info["bytes"], 0)
        for args in [
            ["bench", "source.typ", "-n", "0"],
            ["bench", "source.typ", "-n", "bad"],
            ["bench", "source.typ", "--engine", "typst"],
            ["build", "source.typ", "--engine", "invalid"],
            ["build", "source.typ", "-o"],
            ["build", "source.typ", "-o", "a", "-o", "b"],
            ["build", "source.typ", "--svg", "-"],
            ["compile", "-", "--timing"],
            ["compile", "source.typ", "out.png", "--svg", "preview.svg"],
            ["compile", "--engine", "native", "--pages=1", "source.typ"],
            ["compile", "--engine=native", "--package-path=x", "--package-path=y", "source.typ"],
            ["compile", "source.typ", "--imaginary"],
            ["watch", "source.typ", "--engine=native"],
            ["watch", "source.typ", "--svg", "extra.svg"],
        ]:
            with self.subTest(args=args):
                self.invoke(*args, status=2)

    def test_runtime_configuration_errors_and_typrst_option_conflicts(self):
        for args, message in [
            (["compile", "-", "-", "--deps", "-"], b"stdout"),
            (["c", "source.typ", "out.gif"], b"infer output format"),
            (["watch", "source.typ", "-"], b"stdout"),
            (["w", "source.typ", "--deps=-"], b"stdout"),
        ]:
            with self.subTest(args=args):
                self.assertIn(message, self.invoke(*args, status=1).stderr)
        for flags in [
            ["--svg", "one.svg", "--svg=two.svg"],
            ["--engine", "auto", "--engine=typst"],
            ["--typst=a", "--typst=b"],
            ["-o", "out.pdf", "second.pdf"],
            ["--timing=trace.json"],
            ["--typst", "--engine", "typst"],
        ]:
            with self.subTest(flags=flags):
                self.invoke("build", "source.typ", *flags, status=2)

    def test_dependency_output_conflicts_stop_before_writing(self):
        data = self.root / "data.pdf"
        data.write_bytes(b"42")
        module = self.root / "module.typ"
        module.write_text('#let label = read("data.pdf")\n', encoding="utf-8")
        for source in (
            '#read("data.pdf")', '#let bytes = read("data.pdf", encoding: none)',
            '#json("data.pdf")', '#csv("data.pdf")', '#table(columns: 1, [#read("data.pdf")])',
            '- #read("data.pdf")', '#let body() = [#read("data.pdf")]\n#body()',
            '#set document(title: [#read("data.pdf")])\n#title()',
            '#set page(header: [#read("data.pdf")])\nText.',
            '#import "module.typ": label\n#label',
        ):
            with self.subTest(source=source):
                self.input.write_text(source, encoding="utf-8")
                result = self.invoke("build", "source.typ", "-o", "data.pdf", status=2)
                self.assertIn(b"an output would replace an input file", result.stderr)
                self.assertEqual(data.read_bytes(), b"42")
        self.input.write_text('#if false [#read("data.pdf")]\nSafe.', encoding="utf-8")
        self.invoke("build", "source.typ", "-o", "data.pdf", "--engine=native")
        self.assertTrue(data.read_bytes().startswith(b"%PDF-"))

    @unittest.skipUnless(os.name == "posix", "requires hard links")
    def test_companion_cannot_replace_module_or_indirect_dependency(self):
        payload = self.root / "payload"
        payload.write_bytes(b"Title")
        module = self.root / "module.typ"
        module.write_text('#let label = read("payload")', encoding="utf-8")
        self.input.write_text('#import "module.typ": label\n#label', encoding="utf-8")
        for path in (module, payload):
            with self.subTest(path=path):
                original = path.read_bytes()
                preview = self.root / (path.name + ".svg")
                os.link(path, preview)
                result = self.invoke("build", "source.typ", "-o", self.out, "--svg", preview, status=2)
                self.assertIn(b"an output would replace an input file", result.stderr)
                self.assertEqual(preview.read_bytes(), original)
                self.assertEqual(path.read_bytes(), original)
                self.assertFalse(self.out.exists())

    def test_input_and_outputs_must_be_distinct(self):
        original = self.input.read_bytes()
        paths = ["source.typ", "./source.typ", str(self.input)]
        if os.name == "posix":
            link = self.root / "alias.pdf"
            link.symlink_to(self.input)
            hardlink = self.root / "hardlink.pdf"
            os.link(self.input, hardlink)
            paths.extend([link, hardlink])
        for path in paths:
            with self.subTest(path=path):
                self.invoke("build", "source.typ", "-o", path, status=1)
                self.invoke("build", "source.typ", "-o", "out.pdf", "--svg", path, status=1)
                self.invoke("build", "source.typ", "--deps", path, status=1)
                self.assertEqual(original, self.input.read_bytes())
                self.assertFalse(self.out.exists())
        self.invoke("build", "source.typ", "-o", "out.pdf", "--svg", "./out.pdf", status=1)
        self.assertFalse(self.out.exists())
        self.out.write_bytes(b"source bytes")
        self.invoke("build", "out.pdf", status=1)
        self.assertEqual(self.out.read_bytes(), b"source bytes")

    @unittest.skipUnless(os.name == "posix", "POSIX links and FIFOs")
    def test_non_regular_and_symlink_targets(self):
        target = self.root / "result.pdf"
        target.write_bytes(b"old")
        self.out.symlink_to(target)
        self.invoke("build", "source.typ", "-o", "out.pdf")
        self.assertTrue(self.out.is_symlink())
        self.assertTrue(target.read_bytes().startswith(b"%PDF-"))
        fifo = self.root / "fifo"
        os.mkfifo(fifo)
        self.invoke("build", "source.typ", "-o", "fifo", status=1)
        self.assertTrue(fifo.is_fifo())
        (self.root / "alias").symlink_to(self.root, target_is_directory=True)
        self.invoke("build", "source.typ", "-o", "new", "--svg", "alias/new", status=1)
        self.assertFalse((self.root / "new").exists())

    @unittest.skipUnless(os.name == "posix", "raw POSIX argv")
    def test_invalid_path_does_not_write_a_lossy_filename(self):
        literal = self.root / "\uFFFD.pdf"
        literal.write_bytes(b"old")
        self.invoke("build", "source.typ", "-o", b"\xff.pdf", status=2)
        self.assertEqual(literal.read_bytes(), b"old")
        self.invoke("build", "source.typ", "-o", literal)
        self.assertTrue(literal.read_bytes().startswith(b"%PDF-"))

    def test_unsupported_and_missing_compiler_do_not_replace_output(self):
        self.input.write_text('café #show regex("a"): it => [A]\n', encoding="utf-8")
        self.out.write_bytes(b"old")
        result = self.invoke("build", "source.typ", "-o", "out.pdf", "--engine=native", status=1)
        self.assertIn(b"source.typ:1:6:", result.stderr)
        self.assertIn(b"unsupported by native engine", result.stderr)
        self.assertEqual(self.out.read_bytes(), b"old")
        result = self.invoke("build", "source.typ", "-o", "out.pdf", "--engine=typst", status=1)
        self.assertIn(b"TYPRST_TYPST", result.stderr)
        self.assertEqual(self.out.read_bytes(), b"old")
        self.invoke("build", "source.typ", "-o", "out.pdf")
        self.assertTrue(self.out.read_bytes().startswith(b"%PDF-"))

    def test_page_templates_protect_existing_and_future_targets(self):
        source = self.root / "page-12.svg"
        source.write_bytes(b"Hello")
        for target in ["page-{p}.svg", "page-{0p}.svg", "page-{n}.svg", "page-1{p}.svg"]:
            result = self.invoke("compile", source, target, status=1)
            self.assertIn(b"overwrite", result.stderr)
        result = self.invoke("watch", "source.typ", "img-{p}.png", "--deps", "img-2.png", status=1)
        self.assertIn(b"overwrite", result.stderr)
        if os.name == "posix":
            os.link(source, self.root / "alias-01.svg")
            result = self.invoke("compile", source, "alias-{0p}.svg", status=1)
            self.assertIn(b"distinct", result.stderr)
        self.assertEqual(source.read_bytes(), b"Hello")

    @unittest.skipUnless(os.name == "posix", "file links")
    def test_numbered_directories_protect_links_and_side_files(self):
        original = self.input.read_bytes()
        folder = self.root / "dir-1"
        folder.mkdir()
        (folder / "link.svg").symlink_to(self.input)
        os.link(self.input, folder / "hard.svg")
        (self.root / "alias").symlink_to(folder)
        for command, template in [
            ("c", "dir-{p}/link.svg"),
            ("compile", "dir-{n}/hard.svg"),
            ("w", "dir-{0p}/hard.svg"),
            ("watch", "dir-{t}/../dir-{p}/link.svg"),
        ]:
            with self.subTest(template=template):
                result = self.invoke(command, "source.typ", template, status=1)
                self.assertNotIn(b"cannot start", result.stderr)
        result = self.invoke("c", "source.typ", "dir-{p}/x.svg", "--deps", "alias/x.svg", status=1)
        self.assertIn(b"overwrite", result.stderr)
        result = self.invoke("w", "new-5/view.svg", "new-{p}/view.svg", status=1)
        self.assertIn(b"overwrite", result.stderr)
        self.assertEqual(original, self.input.read_bytes())

    @unittest.skipUnless(os.name == "posix", "executable test scripts")
    def test_watch_forwards_once_and_propagates_status(self):
        compiler = self.script(
            "fake watcher",
            "import json\njson.dump(sys.argv[1:], open('watch.json', 'w'))\nsys.exit(19)",
        )
        self.invoke(
            "watch", "--typst", compiler, "source.typ", "out.html", "--no-serve", "--port", "4123",
            "--no-reload", "--features=html", "--root", ".", "--input", "key=with space",
            "--deps", "deps.json", "--timings", "trace.json", "--open=viewer", status=19,
        )
        argv = json.loads((self.root / "watch.json").read_text())
        self.assertEqual(argv[:3], ["watch", "--format", "html"])
        self.assertEqual(argv[-3:], ["--", "source.typ", "out.html"])
        self.assertCountEqual(argv[3:-3], [
            "--no-serve", "--port=4123", "--no-reload", "--features=html", "--root=.",
            "--input=key=with space", "--deps=deps.json", "--timings=trace.json", "--open=viewer",
        ])
        self.invoke("--color=never", "--cert", "my cert.pem", "w", "--typst", compiler,
                    "source.typ", "page-{n}.SVG", status=19)
        argv = json.loads((self.root / "watch.json").read_text())
        self.assertEqual(argv[:5], ["--color=never", "--cert=my cert.pem", "watch", "--format", "svg"])
        result = self.invoke("watch", "source.typ", "--format=pdf", "source.typ", status=1)
        self.assertIn(b"distinct", result.stderr)
        result = self.invoke("watch", "--typst", BIN, "source.typ", status=1)
        self.assertIn(b"recursive", result.stderr)

    @unittest.skipUnless(os.name == "posix", "POSIX process termination")
    def test_compiler_signal_preserves_pdf_and_watch_exposes_signal(self):
        self.out.write_bytes(b"old")
        compiler = self.script(
            "interrupted compiler",
            "import signal\n"
            "if sys.argv[1] == 'compile': open(sys.argv[-1], 'wb').write(b'partial')\n"
            "os.kill(os.getpid(), signal.SIGTERM)",
        )
        result = self.invoke("compile", "--engine=typst", "--typst", compiler,
                             "source.typ", "out.pdf", status=1)
        self.assertIn(b"Typst terminated", result.stderr)
        self.assertEqual(self.out.read_bytes(), b"old")
        self.assertFalse(list(self.root.glob(".typrst-export-*")))
        self.invoke("watch", "--typst", compiler, "source.typ", "out.pdf", status=-signal.SIGTERM)

    @unittest.skipUnless(os.name == "posix", "executable test scripts")
    def test_partial_compiler_and_bad_preview(self):
        self.out.write_bytes(b"old")
        for body, status in [
            ("open(sys.argv[-1], 'wb').write(b'partial')\nsys.exit(17)", 17),
            ("open(sys.argv[-1], 'wb').write(b'not a pdf')", 1),
            ("open(sys.argv[-1], 'wb').write(b'%PDF-1.7 truncated')", 1),
            ("if 'svg' in sys.argv: sys.exit(11)\nopen(sys.argv[-1], 'wb').write(b'%PDF-1.7\\n%%EOF')", 11),
        ]:
            with self.subTest(status=status):
                compiler = self.script("compiler", body)
                self.invoke("compile", "--engine=typst", "--typst", compiler, "source.typ", "out.pdf",
                            "--svg", "preview.svg", status=status)
                self.assertEqual(self.out.read_bytes(), b"old")
                self.assertFalse((self.root / "preview.svg").exists())
                self.assertFalse(list(self.root.glob("*.blood-tmp-*")))

    @unittest.skipUnless(os.name == "posix", "executable test scripts")
    def test_truncated_svg_from_successful_backend_preserves_both_outputs(self):
        self.out.write_bytes(b"old pdf")
        preview = self.root / "preview.svg"
        preview.write_bytes(b"old svg")
        compiler = self.script(
            "incomplete renderer",
            "body = b'<svg width=bad><path/>' if 'svg' in sys.argv else b'%PDF-1.7\\n%%EOF'\n"
            "open(sys.argv[-1].replace('{0p}', '1'), 'wb').write(body)",
        )
        result = self.invoke("build", "source.typ", "--engine=typst", "--typst", compiler,
                             "-o", "out.pdf", "--svg", preview, status=1)
        self.assertIn(b"incomplete Typst SVG", result.stderr)
        self.assertEqual(self.out.read_bytes(), b"old pdf")
        self.assertEqual(preview.read_bytes(), b"old svg")

    @unittest.skipUnless(os.name == "posix", "executable test scripts")
    def test_argv_is_literal_and_recursion_is_rejected(self):
        name = "-$x; touch UNEXPECTED.typ"
        (self.root / name).write_bytes(b'#eval("str(1 + 2)")')
        compiler = self.script(
            "official compiler",
            "import json\njson.dump(sys.argv, open('argv.json', 'w'))\nsys.exit(23)",
        )
        self.invoke("build", "--typst", compiler, "--", name, "out.pdf", status=23)
        args = json.loads((self.root / "argv.json").read_text())
        self.assertEqual(args[-3:-1], ["--", name])
        self.assertFalse((self.root / "UNEXPECTED.typ").exists())
        alias = self.root / "typst"
        alias.symlink_to(BIN)
        wrapper = self.script(
            "wrapper",
            f"os.execv({str(BIN)!r}, [{str(BIN)!r}, 'compile', 'source.typ', 'nested.pdf'])",
        )
        for exe in [BIN, alias, wrapper]:
            result = self.invoke("compile", "--engine=typst", "--typst", exe, "source.typ", status=1)
            self.assertIn(b"recursive", result.stderr)
        self.assertFalse((self.root / "nested.pdf").exists())


@unittest.skipUnless(ORACLE, "install Typst or set TYPRST_TYPST to run differential tests")
class TypstCli(CliCase):
    def setUp(self):
        super().setUp()
        self.env["TYPRST_TYPST"] = ORACLE

    def oracle(self, *args, stdin=None):
        return subprocess.run(
            [ORACLE, "compile", *args], cwd=self.root, input=stdin, capture_output=True,
            env=self.env, check=True, timeout=15,
        ).stdout

    def test_auto_and_explicit_reference(self):
        for source, mode in [
            ('#eval("str(1 + 2)")', "auto"),
            ('#show regex("a"): it => [A]\n= A heading', "auto"),
            ("ordinary text", "typst"),
        ]:
            with self.subTest(mode=mode, source=source):
                self.input.write_text(source, encoding="utf-8")
                expected = self.oracle("source.typ", "-")
                env = alone(self.env) if mode == "auto" else self.env
                result = self.invoke("compile", "source.typ", "out.pdf", "--engine", mode, "--timing", env=env)
                self.assertIn(b"engine=blood" if mode == "auto" else b"engine=typst", result.stderr)
                assert_same_pdf(self, self.out.read_bytes(), expected)
                self.assertEqual(self.out.read_bytes(), expected)

    def test_stdin_and_stdout_are_binary_safe(self):
        source = b"#set page(width: 9cm)\n$ x / 2 $\n"
        expected = self.oracle("-", "-", stdin=source)
        result = self.invoke("compile", "-", "-", "--timing", stdin=source)
        self.assertEqual(result.stdout, expected)
        self.invoke("build", "-", "-o", "out.pdf", stdin=source)
        self.assertEqual(self.out.read_bytes(), expected)

    def test_project_flags_and_dependency_paths(self):
        (self.root / "part.typ").write_text("Included file", encoding="utf-8")
        self.input.write_text('#include "/part.typ"\n#sys.inputs.name', encoding="utf-8")
        opts = ["--root=.", "--input", "name=with spaces = ok", "--pretty", "-j1"]
        expected = self.oracle("source.typ", "-", *opts)
        self.invoke("compile", *opts, "source.typ", "out.pdf", "--deps=deps.json", "--timings", "time.json")
        self.assertEqual(self.out.read_bytes(), expected)
        report = json.loads((self.root / "deps.json").read_text())
        self.assertEqual(set(report["inputs"]), {"source.typ", "part.typ"})
        self.assertEqual(report["outputs"], ["out.pdf"])
        self.assertTrue(json.loads((self.root / "time.json").read_text()))
        self.invoke("compile", *opts, "source.typ", "out.pdf", "--deps", "make.d", "--deps-format=make")
        self.assertTrue((self.root / "make.d").read_text().startswith("out.pdf:"))
        result = self.invoke("compile", *opts, "source.typ", "out.pdf", "--deps=-", "--deps-format", "zero")
        self.assertEqual(set(result.stdout.rstrip(b"\0").split(b"\0")), {b"part.typ", b"source.typ"})

    def test_local_package(self):
        package = self.root / "packages/local/demo/1.0.0"
        package.mkdir(parents=True)
        (package / "typst.toml").write_text(
            '[package]\nname = "demo"\nversion = "1.0.0"\nentrypoint = "lib.typ"\n', encoding="utf-8")
        (package / "lib.typ").write_text('#let label = [Local package]\n', encoding="utf-8")
        self.input.write_text('#import "@local/demo:1.0.0": label\n#label\n', encoding="utf-8")
        expected = self.oracle("--package-path", "packages", "source.typ", "-")
        self.invoke("build", "source.typ", "-o", "out.pdf", "--package-path=packages", "--engine=typst")
        self.assertEqual(expected, self.out.read_bytes())
        native = self.invoke("compile", "source.typ", "-", "--package-path=packages", "--engine=native")
        result = self.invoke("build", "source.typ", "--timing", env={"TYPST_PACKAGE_PATH": "packages"})
        self.assertIn(b"engine=blood", result.stderr)
        self.assertEqual(expected, self.input.with_suffix(".pdf").read_bytes())
        self.assertTrue(native.stdout.startswith(b"%PDF-"))

    def test_deprecated_make_deps_and_precedence(self):
        legacy = self.root / "legacy.d"
        result = self.invoke("--color", "never", "c", "--make-deps", legacy, "source.typ", "out.pdf")
        self.assertIn(b"deprecated", result.stderr)
        self.assertIn(b"out.pdf", legacy.read_bytes())
        self.assertNotIn(b"typrst-export", legacy.read_bytes())
        self.invoke("compile", "--make-deps", "source.typ", "source.typ", "out.pdf", status=1)
        original = self.input.read_bytes()
        for flags in [
            ["--make-deps", "source.typ", "--deps=modern.json"],
            ["--deps=modern.json", "--make-deps", "source.typ"],
        ]:
            self.invoke("compile", *flags, "source.typ", "out.pdf")
            self.assertEqual(json.loads((self.root / "modern.json").read_text())["outputs"], ["out.pdf"])
            self.assertEqual(self.input.read_bytes(), original)

    def test_page_templates_in_directories_and_large_sparse_preview(self):
        self.input.write_text("\n#pagebreak()\n".join(f"Page {i}" for i in range(1, 13)), encoding="utf-8")
        pages = [2, 10, 12]
        flags = ["--pretty", "--pages=2,10,12"]
        for i in pages:
            (self.root / f"dir-{i:02}").mkdir()
        self.invoke("c", "source.typ", "dir-{n}/p-{p}-of-{t}.svg", *flags)
        self.invoke("build", "source.typ", "-o", "out.pdf", "--svg=preview.svg", *flags)
        images = ElementTree.parse(self.root / "preview.svg").findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual(len(images), len(pages))
        for image, i in zip(images, pages):
            data = base64.b64decode(image.attrib["href"].split(",", 1)[1])
            self.assertEqual(data, (self.root / f"dir-{i:02}" / f"p-{i}-of-12.svg").read_bytes())

    def test_multipage_and_sparse_svg(self):
        self.input.write_text("one #pagebreak() two #pagebreak() three", encoding="utf-8")
        self.invoke("compile", "source.typ", "page-{0p}-of-{t}.svg")
        self.invoke("compile", "source.typ", "out.pdf", "--engine=typst", "--svg", "all.svg")
        images = ElementTree.parse(self.root / "all.svg").findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual(len(images), 3)
        self.invoke("build", "source.typ", "--pages=2", "--svg=part.svg")
        self.assertEqual((self.root / "part.svg").read_bytes(), (self.root / "page-2-of-3.svg").read_bytes())
        self.invoke("compile", "-fpng", "--ppi=48", "--pages", "1", "source.typ")
        self.assertTrue(self.input.with_suffix(".png").read_bytes().startswith(b"\x89PNG"))

    def test_transparent_blank_svg_pages(self):
        self.input.write_text("#set page(fill: none)", encoding="utf-8")
        self.oracle("source.typ", "ref.svg")
        self.invoke("build", "--engine=typst", "source.typ", "--svg", "blank.svg")
        self.assertEqual((self.root / "blank.svg").read_bytes(), (self.root / "ref.svg").read_bytes())
        self.input.write_text("#set page(fill: none, width: 0pt, height: 0pt)\n#pagebreak()", encoding="utf-8")
        self.invoke("build", "--engine=typst", "source.typ", "--svg", "both.svg")
        images = ElementTree.parse(self.root / "both.svg").findall("{http://www.w3.org/2000/svg}image")
        self.assertEqual(len(images), 2)

    def test_empty_page_selection_matches_official_pdf_without_touching_preview(self):
        preview = self.root / "preview.svg"
        preview.write_bytes(b"previous")
        self.oracle("source.typ", "ref.pdf", "--pages=99")
        result = self.invoke("build", "source.typ", "-o", self.out, "--svg", preview, "--pages=99")
        self.assertIn(b"no pages selected", result.stderr)
        self.assertEqual(self.out.read_bytes(), (self.root / "ref.pdf").read_bytes())
        self.assertEqual(preview.read_bytes(), b"previous")

    def test_short_diagnostics_match_typst(self):
        self.input.write_text("#show (", encoding="utf-8")
        args = ["--color=never", "c", "--diagnostic-format=short", "source.typ", "out.pdf"]
        direct = subprocess.run([ORACLE, *args], cwd=self.root, env=self.env, capture_output=True, timeout=10)
        wrapped = self.invoke(*args, status=direct.returncode)
        self.assertEqual(direct.stderr, wrapped.stderr)
        self.assertFalse(self.out.exists())

    def test_environment_and_invalid_input(self):
        result = self.invoke("compile", "source.typ", "out.pdf", "--timing", env={"TYPST_ROOT": "."})
        self.assertIn(b"engine=blood", result.stderr)
        result = self.invoke("build", "source.typ", "--engine=native", env={"TYPST_ROOT": "."}, status=1)
        self.assertIn(b"TYPST_ROOT requires --engine auto or typst", result.stderr)
        self.out.write_bytes(b"old")
        self.input.write_text("#show (", encoding="utf-8")
        result = self.invoke("build", "source.typ", "-o", "out.pdf", "--svg", "out.svg", status=1)
        self.assertIn(b"source.typ", result.stderr)
        self.assertEqual(self.out.read_bytes(), b"old")
        self.assertFalse((self.root / "out.svg").exists())


if __name__ == "__main__":
    unittest.main()
