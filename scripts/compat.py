#!/usr/bin/env python3
"""Run a foreground Typst worker for repeated `typrst build --compat` edits.

    python -m pip install typst==0.15.2
    python scripts/compat.py main.typ

Run the printed export in the build shell. Stop the worker with Ctrl-C.
"""
import os
from pathlib import Path
import shlex
import signal
import socket
import struct
import sys
import tempfile


def respond(conn, compiler, source, fonts):
    with conn.makefile("rb") as reader:
        request = reader.read(1 << 20)
    message = ""
    try:
        if len(request) == 1 << 20:
            raise ValueError("request too large")
        fmt, epoch, path, *dirs = os.fsdecode(request).split("\0")
        if path != source:
            raise ValueError(f"worker only serves {source}")
        if dirs != fonts:
            raise ValueError("worker font paths differ; check TYPRST_FONT_PATHS or TYPST_FONT_PATHS")
        if fmt not in ("pdf", "svg"):
            raise ValueError("expected pdf or svg")

        data, warnings = compiler.compile_with_warnings(
            format=fmt, timestamp=int(epoch) if epoch else None
        )
        message = "".join(w.diagnostic for w in warnings)
        if isinstance(data, list):
            if len(data) != 1:
                raise ValueError("cannot write multiple pages to one SVG")
            data = data[0]
        if not data:
            raise ValueError("empty Typst output")
    except Exception as exc:
        data = b""
        message += getattr(exc, "diagnostic", str(exc)) + "\n"

    diagnostics = message.encode(errors="replace")
    conn.sendall(struct.pack("<II", len(diagnostics), len(data)) + diagnostics)
    conn.sendall(data)


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: python scripts/compat.py main.typ")
    try:
        import typst
    except ImportError:
        typst = None
    if getattr(typst, "__version__", None) != "0.15.2":
        sys.exit("install the worker dependency: python -m pip install typst==0.15.2")

    source = str(Path(sys.argv[1]).resolve(strict=True))
    if not os.path.isfile(source):
        sys.exit(f"not a file: {source}")
    paths = os.environ.get("TYPRST_FONT_PATHS", "").split(os.pathsep)
    if not any(paths):
        paths = os.environ.get("TYPST_FONT_PATHS", "").split(os.pathsep)
    fonts = [str(Path(p).resolve(strict=True)) for p in paths if p]
    compiler = typst.Compiler(source, font_paths=fonts)

    with tempfile.TemporaryDirectory(prefix="typrst-") as private:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
            address = os.path.join(private, "s")
            server.bind(address)
            server.listen()
            print(f"export TYPRST_COMPAT_SOCKET={shlex.quote(address)}", flush=True)
            while True:
                conn, _ = server.accept()
                with conn:
                    conn.settimeout(10)
                    try:
                        respond(conn, compiler, source, fonts)
                    except OSError:
                        pass  # A timed-out or disconnected caller must not stop the worker.


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda *_: sys.exit())
    try:
        main()
    except KeyboardInterrupt:
        pass
    except OSError as exc:
        sys.exit(str(exc))
