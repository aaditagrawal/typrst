#!/usr/bin/env python3
"""Install pinned tools or optional fonts in this checkout."""
import argparse
import hashlib
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import tempfile

TOOLS = Path(__file__).resolve().parents[1] / ".tools"
BLOOD = "0.0.20"
TYPST = "0.15.1"
# typst-assets checksum from Typst 0.15.1's Cargo.lock.
ASSETS_SHA = "bcee505dac6702dd1c5e65aa2e94a6179d19ee09e2e5637d7313db91765dc4e0"
# tools/install/install.sh at the pinned Blood release. The installer checks
# its toolchain archive against the release's published SHA256SUMS.txt.
INSTALLER_SHA = "2e2c0e901fda87443130bc45e69678974c581a466e645b441b3dc0d0dfe44ab8"
# Archive digests published on github.com/typst/typst/releases/tag/v0.15.1.
ARCHIVES = {
    ("Linux", "x86_64"): ("x86_64-unknown-linux-musl",
                          "a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c"),
    ("Linux", "aarch64"): ("aarch64-unknown-linux-musl",
                           "5aa8d74a3d906e60ea12a66ac2f37f8eef1b14cbad7182a745e393a10c23dcee"),
    ("Darwin", "arm64"): ("aarch64-apple-darwin",
                          "48f62ed034aa3a7978309579ac6ca00045e2ef0da73114e8af27cfd8e74dc05a"),
}


# Official, unmodified Noto releases. Their OFL 1.1 files are identical.
# The regular CJK collections include all regional variants.
OFL = "6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2"
NOTO = {
    "emoji": {
        "LICENSE": ("googlefonts/noto-emoji/v2.051/fonts/LICENSE", 4301, OFL),
        "NotoColorEmoji.ttf": ("googlefonts/noto-emoji/v2.051/fonts/NotoColorEmoji.ttf", 10673480,
                               "72a635cb3d2f3524c51620cdde406b217204e8a6a06c6a096ff8ed4b5fd6e27b"),
    },
    "cjk": {
        "LICENSE": ("notofonts/noto-cjk/Sans2.004/LICENSE", 4301, OFL),
        "NotoSansCJK-Regular.ttc": ("notofonts/noto-cjk/Sans2.004/Sans/OTC/NotoSansCJK-Regular.ttc", 19484784,
                                    "b76b0433203017ca80401b2ee0dd69350349871c4b19d504c34dbdd80541690a"),
        "NotoSerifCJK-Regular.ttc": ("notofonts/noto-cjk/Serif2.003/Serif/OTC/NotoSerifCJK-Regular.ttc", 26411360,
                                     "5d9c31a059600193c9d7968a998bde886ccdc77e934006ad243b41794c496a7d"),
    },
}


def fetch(url, path, expected):
    subprocess.run(["curl", "-fsSL", "--proto", "=https", "--proto-redir", "=https",
                    "--retry", "2", "--max-time", "180", "-o", path, url], check=True)
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise SystemExit(f"Checksum mismatch for {url}")


def install_newcm(archive):
    package = f"typst-assets-{TYPST}"
    target = TOOLS / package
    fonts = [f"files/fonts/NewCM10-{style}.otf" for style in ("Regular", "Bold", "Italic", "BoldItalic")]
    members = ["LICENSE", "NOTICE", *fonts]
    with tempfile.TemporaryDirectory(dir=TOOLS) as workdir:
        stage = Path(workdir) / package
        if archive is None:
            archive = stage.parent / f"{package}.crate"
            fetch(f"https://static.crates.io/crates/typst-assets/{package}.crate", archive, ASSETS_SHA)
        elif hashlib.sha256(archive.read_bytes()).hexdigest() != ASSETS_SHA:
            raise SystemExit(f"Checksum mismatch for {archive}")
        with tarfile.open(archive, "r:gz") as bundle:
            for name in members:
                entry = bundle.getmember(f"{package}/{name}")
                if not entry.isfile():
                    raise SystemExit(f"Expected a regular file in the pinned archive at {name}")
                path = stage / name
                path.parent.mkdir(parents=True, exist_ok=True)
                with bundle.extractfile(entry) as src:
                    path.write_bytes(src.read())
        if target.exists() or target.is_symlink():
            if target.is_symlink() or any(
                    (target / name).is_symlink() or not (target / name).is_file()
                    or (target / name).read_bytes() != (stage / name).read_bytes()
                    for name in members):
                raise SystemExit(f"Refusing to replace an existing, different installation at {target}")
        else:
            stage.rename(target)
    print(f"Verified New Computer Modern in {target / 'files/fonts'}")
    print("Source scripts/env.sh in the checkout to enable these fonts.")


def verify_noto(directory, files):
    if directory.is_symlink() or not directory.is_dir():
        raise SystemExit(f"Expected a directory at {directory}")
    if {p.name for p in directory.iterdir()} != set(files):
        raise SystemExit(f"Missing or unexpected files in {directory}")
    for name, (_, size, digest) in files.items():
        path = directory / name
        if path.is_symlink() or not path.is_file() or path.stat().st_size != size:
            raise SystemExit(f"Unexpected file or size at {path}")
        with path.open("rb") as src:
            checksum = hashlib.sha256()
            for chunk in iter(lambda: src.read(1024 * 1024), b""):
                checksum.update(chunk)
        if checksum.hexdigest() != digest:
            raise SystemExit(f"Checksum mismatch for {path}")


def install_noto(profile, source, check):
    files = NOTO[profile]
    target = TOOLS / f"noto-{profile}"
    if check or target.exists() or target.is_symlink():
        verify_noto(target, files)
    else:
        TOOLS.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=TOOLS) as workdir:
            stage = Path(workdir) / target.name
            stage.mkdir()
            for name, (remote, size, digest) in files.items():
                if source is None:
                    fetch(f"https://raw.githubusercontent.com/{remote}", stage / name, digest)
                else:
                    path = source / name
                    if path.is_symlink() or not path.is_file() or path.stat().st_size != size:
                        raise SystemExit(f"Expected a regular file of {size} bytes at {path}")
                    shutil.copyfile(path, stage / name)
            verify_noto(stage, files)
            stage.rename(target)
    print(f"Verified {', '.join(files)} in {target}")
    print("See docs/fonts.md for explicit native builds with TYPST_FONT_PATHS.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--emoji", dest="noto", action="store_const", const="emoji",
                       help="install Noto Color Emoji 2.051 only")
    group.add_argument("--cjk", dest="noto", action="store_const", const="cjk",
                       help="install regular Noto Sans CJK 2.004 and Serif CJK 2.003 collections only")
    group.add_argument("--newcm", action="store_true", help="install only the optional NewCM10 text fonts")
    parser.add_argument("--archive", type=Path, help="local typst-assets .crate archive for --newcm")
    offline = parser.add_mutually_exclusive_group()
    offline.add_argument("--font-source", type=Path, help="local directory with the --emoji or --cjk files and LICENSE")
    offline.add_argument("--check", action="store_true", help="verify an installed --emoji or --cjk set offline")
    args = parser.parse_args()
    if args.noto:
        if args.archive:
            parser.error("--archive requires --newcm")
        install_noto(args.noto, args.font_source, args.check)
        return
    if args.check or args.font_source:
        parser.error("--check and --font-source require --emoji or --cjk")
    if args.newcm:
        TOOLS.mkdir(exist_ok=True)
        install_newcm(args.archive)
        return
    if args.archive:
        parser.error("--archive requires --newcm")
    target = platform.system(), platform.machine()
    if target not in ARCHIVES:
        raise SystemExit(f"Install Blood {BLOOD} and Typst {TYPST} manually on {target}.")
    triple, digest = ARCHIVES[target]
    TOOLS.mkdir(exist_ok=True)
    blood = TOOLS / "blood" / "bin" / "blood"
    typst = TOOLS / f"typst-{TYPST}" / "typst"
    with tempfile.TemporaryDirectory(dir=TOOLS) as workdir:
        staging = Path(workdir)
        if not blood.is_file():
            installer = staging / "install.sh"
            fetch(f"https://raw.githubusercontent.com/anomalyco/blood/v{BLOOD}/tools/install/install.sh",
                  installer, INSTALLER_SHA)
            subprocess.run(["sh", installer, "--version", BLOOD, "--repo", "anomalyco/blood",
                            "--root", TOOLS / "blood"], check=True)
        if not typst.is_file():
            archive = f"typst-{triple}.tar.xz"
            fetch(f"https://github.com/typst/typst/releases/download/v{TYPST}/{archive}",
                  staging / archive, digest)
            subprocess.run(["tar", "-xJf", archive], cwd=staging, check=True)
            (staging / f"typst-{triple}").rename(typst.parent)
    for program, version in [(blood, BLOOD), (typst, TYPST)]:
        actual = subprocess.check_output([program, "--version"], text=True).strip()
        if version not in actual.split():
            raise SystemExit(f"Expected {program} {version}, got {actual}")
        print(actual)
    print("Run make, then source scripts/env.sh from the repository root for direct CLI use.")


if __name__ == "__main__":
    main()
