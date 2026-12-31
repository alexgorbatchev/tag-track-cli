#!/usr/bin/env python3
"""The disk cache uses the released CLI's paths and records, and rewriting a file keeps every frame.

    shared-cache.py <blood-binary> [released-binary]

Providers are a loopback stub. With a released binary, each build also reads what the other wrote,
with the network denied where sandbox-exec exists.
"""

import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import zlib

OFFLINE = [shutil.which("sandbox-exec"), "-p", "(version 1)(allow default)(deny network*)"]


class Providers(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.reply({"track": {"key": "1", "title": "Stub Tune", "subtitle": "Stub Artist"}})

    def do_GET(self):
        self.reply({"results": [], "recordings": [], "images": []})


def run(binary, env, *args, wrap=()):
    result = subprocess.run([*wrap, binary, "--json", *args], env=env, capture_output=True, text=True, timeout=120)
    assert result.returncode == 0, result.stdout + result.stderr
    return json.loads(result.stdout)["results"][0]["metadata"]["source"]


def check_cache(root, blood, released, base):
    home = root / "home"
    home.mkdir()
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "XDG_CACHE_HOME": str(root / "cache"),
           "XDG_DATA_HOME": str(root / "data"), "NO_PROXY": "127.0.0.1"}
    stubbed = env | {f"TAG_TRACK_{name}_URL": f"{base}/{name.lower()}"
                     for name in ("ITUNES", "MUSICBRAINZ", "COVERS", "SHAZAM")}
    audio = root / "Stub Artist - Stub Tune.mp3"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=duration=8", "-y", audio], check=True)
    update = ("track", "update", "--dry-run", "--", str(audio))
    assert run(blood, stubbed, *update) == "Shazam API"

    content = hashlib.sha256(audio.read_bytes()).hexdigest()
    cache = root / "cache" / "tag-track"
    for space, key in (("metadata", f"{content}:Stub Artist - Stub Tune:Stub Artist:Stub Tune"), ("shazam", content)):
        record = json.loads((cache / space / f"{hashlib.sha256(key.encode()).hexdigest()}.json").read_text())
        assert record["expires"] > 0 and record["data"]["title"] == "Stub Tune", record
    assert run(blood, env, *update) == "Shazam API [cached]"

    assert run(blood, stubbed, "track", "update", "--dry-run", "--refresh", "--", str(audio)) == "Shazam API"
    assert not list(cache.glob(".refresh-*")), "staging left behind"

    if released:
        wrap = OFFLINE if OFFLINE[0] else []
        retitled = ("track", "update", "--dry-run", "--title", "Other", "--", str(audio))
        assert run(released, env, *update, wrap=wrap) == "Shazam API [cached]"
        # The released build recognizes from our entry, then stores one that we read.
        assert run(released, env, *retitled, wrap=wrap) == "Shazam API"
        assert run(blood, env, *retitled) == "Shazam API [cached]"


def check_frames(root, blood):
    def frame(name, flags, body):
        return name + struct.pack(">I", len(body)) + bytes([0, flags]) + body

    text = b"\x00compressed composer " * 8
    frames = [frame(b"TCOM", 0x80, struct.pack(">I", len(text)) + zlib.compress(text)),
              frame(b"PRIV", 0x40, b"\x90" + bytes(range(256))),
              frame(b"TCOP", 0x20, b"\x05\x00grouped")]
    body = b"".join(frames)
    size = bytes((len(body) >> shift) & 127 for shift in (21, 14, 7, 0))
    plain = root / "plain.mp3"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=duration=1",
                    "-id3v2_version", "0", "-write_xing", "0", "-y", plain], check=True)
    audio = plain.read_bytes()
    tagged = root / "tagged.mp3"
    tagged.write_bytes(b"ID3\x03\x00\x00" + size + body + audio)
    env = {"PATH": os.environ["PATH"], "HOME": str(root), "XDG_CACHE_HOME": str(root / "cache")}
    subprocess.run([blood, "--json", "track", "update", "--no-lookup", "--title", "New", "--", tagged],
                   env=env, check=True, capture_output=True, timeout=120)
    written = tagged.read_bytes()
    assert all(kept in written for kept in frames), "a frame was dropped or changed"
    assert written.endswith(audio), "audio changed"


def main():
    blood = os.path.abspath(sys.argv[1])
    released = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 else None
    server = ThreadingHTTPServer(("127.0.0.1", 0), Providers)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix="tag-track-cache.") as temporary:
            root = Path(temporary)
            check_frames(root, blood)
            check_cache(root, blood, released, f"http://127.0.0.1:{server.server_port}")
    finally:
        server.shutdown()
        server.server_close()
    print("shared cache and frame preservation: ok")


if __name__ == "__main__":
    main()
