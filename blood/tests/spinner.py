#!/usr/bin/env python3
"""Check the terminal spinner against the Rust binary.

usage: spinner.py <blood-binary> [rust-binary]

Stderr is a pseudo-terminal and recognition uses the built-in delayed fixture, so
several frames are drawn. The fixture answers recognition, so nothing reaches a provider.
"""
import os, pty, re, select, subprocess, sys, tempfile, time
from pathlib import Path

binaries = [os.path.abspath(p) for p in sys.argv[1:3]]
wrap = []
UPDATE = ["track", "update", "tone.flac", "-o", "out"]
CASES = {"update": (UPDATE, "Identifying and tagging audio"),
         "edit": (["tone.flac", "--no-lookup", "--title", "T", "-o", "out"], None),
         "json": (["--json", *UPDATE], None), "verbose": (["--verbose", *UPDATE], None)}


def stderr_of(binary, argv):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory).resolve()
        subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-f", "lavfi", "-i",
                        "sine=frequency=440:duration=1", root / "tone.flac"], check=True, timeout=30)
        env = {"PATH": os.environ["PATH"], "HOME": str(root), "TERM": "xterm", "TAG_TRACK_FIXTURE": "delayed",
               "TAG_TRACK_FIXTURE_STATE": str(root)}
        primary, secondary = pty.openpty()
        process = subprocess.Popen([*wrap, binary, *argv], cwd=root, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=secondary)
        os.close(secondary)
        data, deadline = b"", time.monotonic() + 60
        try:
            while time.monotonic() < deadline:
                if select.select([primary], [], [], 0.1)[0]:
                    try:
                        chunk = os.read(primary, 4096)
                    except OSError:
                        break
                    if not chunk:
                        break
                    data += chunk
            assert process.wait(timeout=10) == 0, data
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
            os.close(primary)
        return data.decode(errors="replace")


for name, (argv, message) in CASES.items():
    for binary in binaries:
        text = stderr_of(binary, argv)
        frames = set(re.findall(r"([\u2800-\u28ff]) (?:Identifying and tagging|Tagging) audio", text))
        if message is None:
            # A local edit can finish before a second frame, so only the absent cases are strict.
            assert name == "edit" or not frames, (binary, name, text)
            continue
        assert len(frames) >= 3 and message in text, (binary, name, text)
        assert re.search(r"\x1b\[2K[\r\n]*$", text), (binary, name, text[-80:])
print(f"spinner: {len(CASES)} cases, {len(binaries)} binaries")
