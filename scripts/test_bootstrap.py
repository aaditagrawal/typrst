"""Offline tests for the optional Noto downloads and validation."""
import contextlib
import hashlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

try:
    from . import bootstrap
except ImportError:
    import bootstrap


class NotoBootstrapTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.tools = root / "tools"
        self.source = root / "source"
        self.source.mkdir()
        self.files = {}
        for profile, files in bootstrap.NOTO.items():
            self.files[profile] = {}
            for name, (url, _, _) in files.items():
                data = name.encode()
                (self.source / name).write_bytes(data)
                self.files[profile][name] = (url, len(data), hashlib.sha256(data).hexdigest())
        self.enterContext(patch.object(bootstrap, "TOOLS", self.tools))
        self.enterContext(patch.object(bootstrap, "NOTO", self.files))
        self.fetch = self.enterContext(patch.object(bootstrap, "fetch"))

    def invoke(self, *args):
        with patch("sys.argv", ["bootstrap.py", *args]), contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            bootstrap.main()

    def test_local_install_and_recheck(self):
        for profile in self.files:
            target = self.tools / f"noto-{profile}"
            self.invoke("--" + profile, "--font-source", str(self.source))
            self.assertEqual({p.name for p in target.iterdir()}, set(self.files[profile]))
            for path in target.iterdir():
                self.assertEqual(path.read_bytes(), path.name.encode())
            self.invoke("--" + profile, "--check")
            self.invoke("--" + profile)
        self.fetch.assert_not_called()

    def test_release_download_urls_and_staging(self):
        expected = self.files["cjk"]

        def fetch(url, path, digest):
            remote, _, sha = expected[path.name]
            self.assertEqual(url, "https://raw.githubusercontent.com/" + remote)
            self.assertEqual(digest, sha)
            self.assertFalse((self.tools / "noto-cjk").exists())
            path.write_bytes(path.name.encode())

        self.fetch.side_effect = fetch
        self.invoke("--cjk")
        self.assertEqual(self.fetch.call_count, len(expected))
        self.invoke("--cjk", "--check")

    def test_corruption_never_overwrites_existing_or_leaves_partial_install(self):
        target = self.tools / "noto-cjk"
        name = "NotoSerifCJK-Regular.ttc"
        source = self.source / name
        source.write_bytes(b"!" * len(name))
        with self.assertRaisesRegex(SystemExit, "Checksum mismatch"):
            self.invoke("--cjk", "--font-source", str(self.source))
        self.assertFalse(target.exists())
        source.write_bytes(name.encode())
        self.invoke("--cjk", "--font-source", str(self.source))
        bad = target / name
        bad.write_bytes(b"!" * len(name))
        with self.assertRaisesRegex(SystemExit, "Checksum mismatch"):
            self.invoke("--cjk")
        self.assertEqual(bad.read_bytes(), b"!" * len(name))
        self.fetch.assert_not_called()

    def test_reject_extra_font_and_symlink(self):
        self.invoke("--emoji", "--font-source", str(self.source))
        target = self.tools / "noto-emoji"
        extra = target / "other.ttf"
        extra.write_bytes(b"extra")
        with self.assertRaisesRegex(SystemExit, "unexpected files"):
            self.invoke("--emoji", "--check")
        extra.unlink()
        item = target / "LICENSE"
        item.unlink()
        try:
            item.symlink_to(self.source / "LICENSE")
        except OSError as exc:
            self.skipTest(str(exc))
        with self.assertRaisesRegex(SystemExit, "Unexpected file"):
            self.invoke("--emoji", "--check")

    def test_check_does_not_install(self):
        for args in (("--emoji", "--check"), ("--check",), ("--font-source", str(self.source)),
                     ("--newcm", "--cjk"), ("--emoji", "--archive", "font.crate"),
                     ("--cjk", "--check", "--font-source", str(self.source))):
            with self.subTest(args=args), self.assertRaises(SystemExit):
                self.invoke(*args)
        self.assertFalse(self.tools.exists())
        self.fetch.assert_not_called()


if __name__ == "__main__":
    unittest.main()
