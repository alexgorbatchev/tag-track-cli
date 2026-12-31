#!/usr/bin/env python3
"""Run two tag-track binaries over the same generated audio and compare everything they produce.

    pipeline-parity.py <released-binary> <blood-binary> [filter]

The released binary answers lookups through its own loopback evaluation hooks; the port is pointed
at a stub returning the same responses. Networking is limited to loopback where sandbox-exec
exists. Output, exit codes, events, tags, audio packets and artwork must match.
"""

from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import signal
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread
import time

LOOPBACK_ONLY = """(version 1)(allow default)(deny network*)
(allow network* (local ip "localhost:*"))(allow network* (remote ip "localhost:*"))
(allow network* (local unix-socket))(allow network* (remote unix-socket))"""
WRAP = [shutil.which("sandbox-exec"), "-p", LOOPBACK_ONLY] if shutil.which("sandbox-exec") else []
AUDIO = "Fixture input.flac"
SCENARIO = {"name": "match"}


def ffmpeg(*args, **kwargs):
    return subprocess.run(["ffmpeg", "-nostdin", "-v", "error", *args], check=True, capture_output=True, **kwargs).stdout


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, payload, kind="application/json", status=200):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        try:
            self.wfile.write(payload)
        except BrokenPipeError:
            pass

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", "0")))
        if self.path.startswith("/acoustid"):
            return self.reply(b'{"status":"ok","results":[]}')
        name = SCENARIO["name"]
        if name == "unavailable":
            return self.reply(b"", status=503)
        if name == "delayed":
            time.sleep(2)
        if name == "no-match":
            return self.reply(b'{"matches":[]}')
        self.reply(json.dumps({"track": {
            "title": "Fixture Track", "subtitle": "Fixture Artist",
            "images": {"coverart": self.server.root + "/cover.png"}, "genres": {"primary": "Electronic"},
            "sections": [{"metadata": [{"title": "Album", "text": "Fixture Album"},
                                       {"title": "Released", "text": "2020-02-03"}]}]}}).encode())

    def do_GET(self):
        if self.path == "/cover.png":
            return self.reply(self.server.cover, "image/png")
        if self.path == "/broken.png":
            return self.reply(b"", status=404)
        if self.path.startswith("/itunes"):
            return self.reply(b'{"results":[]}')
        if self.path.startswith("/musicbrainz"):
            return self.reply(b'{"recordings":[]}')
        self.reply(b'{"images":[]}')


def inputs(root):
    """The same synthetic library for every run."""
    tags = ["-metadata", "title=Original", "-metadata", "artist=Fixture Artist", "-metadata", "album=Fixture",
            "-metadata", "comment=Owner notes | Source: old | Metadata: stale | Fetched: 2000-01-01",
            "-metadata", "custom_field=preserve me"]
    ffmpeg("-f", "lavfi", "-i", "sine=frequency=440:duration=1.2", *tags, "-c:a", "flac", root / AUDIO)
    ffmpeg("-f", "lavfi", "-i", "sine=frequency=330:duration=1.0", "-c:a", "flac", root / "Ada - Second.flac")
    ffmpeg("-f", "lavfi", "-i", "color=c=blue:s=320x180", "-frames:v", "1", "-threads", "1", root / "cover.png")
    (root / "broken.flac").write_text("not audio\n")
    (root / "noext").write_bytes((root / AUDIO).read_bytes())
    (root / "folder.flac").mkdir()
    (root / "link.flac").symlink_to(AUDIO)


def normalize(data, work):
    # The released binary disables its cache under the evaluation hooks, so it cannot label a cached answer.
    data = data.replace(b" [cached]", b"")
    # The port's metadata library reports no HTTP status for a failed download.
    data = re.sub(rb"(HTTP status client error \(404 Not Found\)|provider request failed) for url", b"<download failed> for url", data)
    # The two tag writers word a rejected file differently.
    data = re.sub(rb"writing tags: [^\n\";]*(\\n[^\n\";]*)*", b"writing tags: <reason>", data)
    data = data.replace(str(work).encode(), b"<work>")
    data = re.sub(rb"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)", b"<time>", data)
    data = re.sub(rb"127\.0\.0\.1:\d+", b"127.0.0.1:<port>", data)
    return re.sub(rb'("job_id":")[0-9a-f]{32}"', rb'\1<job>"', data)


def describe(path, work):
    if path.is_symlink():
        return "link " + os.readlink(path)
    if path.is_dir():
        return "directory"
    if path.suffix != ".flac":
        return path.read_bytes().hex()[:64]
    probe = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format_tags:stream=codec_name,width,height",
                            "-of", "json", path], capture_output=True)
    audio = subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-i", path, "-map", "0:a:0", "-c", "copy",
                            "-f", "hash", "-"], capture_output=True)
    if probe.returncode or audio.returncode:
        return path.read_bytes().hex()[:64]
    # Tag names are case-insensitive and unordered; the two tag writers spell and order them differently.
    report = json.loads(normalize(probe.stdout, work))
    tags = report.get("format", {}).get("tags", {})
    report.get("format", {})["tags"] = {key.lower(): value for key, value in sorted(tags.items(), key=lambda t: t[0].lower())}
    return json.dumps(report, sort_keys=True) + audio.stdout.decode()


def execute(binary, port, scenario, args, work, *, stdin=None, env=None, interrupt=None, listen=False, fd=False):
    root = f"http://127.0.0.1:{port}"
    state = work / ".state"
    environment = {
        "PATH": os.environ["PATH"], "HOME": str(work), "NO_PROXY": "127.0.0.1",
        "XDG_CACHE_HOME": str(state / "cache"), "XDG_DATA_HOME": str(state / "data"), "ACOUSTID_CLIENT": "",
        # Read by the released binary.
        "TAG_TRACK_FIXTURE": scenario, "TAG_TRACK_FIXTURE_STATE": str(state / "fixture"),
        "TAG_TRACK_FIXTURE_COVER_URL": root + "/cover.png",
        # Read by the port.
        "TAG_TRACK_SHAZAM_URL": root + "/recognize", "TAG_TRACK_ITUNES_URL": root + "/itunes",
        "TAG_TRACK_MUSICBRAINZ_URL": root + "/musicbrainz", "TAG_TRACK_COVERS_URL": root,
        "TAG_TRACK_ACOUSTID_URL": root + "/acoustid",
        **{key: value.replace("<root>", root) for key, value in (env or {}).items()},
    }
    args = [a.replace("<root>", root) for a in args]
    received, listener, pipe = [], None, None
    if listen:
        # macOS limits socket paths to about 100 bytes, so the socket gets a short directory.
        directory = TemporaryDirectory(dir="/tmp", prefix="tt-")
        address = directory.name + "/events"
        listener = socket.socket(socket.AF_UNIX)
        listener.bind(address)
        listener.listen(1)

        def collect():
            peer, _ = listener.accept()
            while chunk := peer.recv(65536):
                received.append(chunk)

        reader = Thread(target=collect, daemon=True)
        reader.start()
        args = [a.replace("<socket>", "unix://" + address) for a in args]
    if fd:
        read_end, write_end = os.pipe()
        args = [a.replace("<fd>", f"fd://{write_end}") for a in args]
        pipe = (read_end, write_end)
    process = subprocess.Popen([*WRAP, binary, *args], cwd=work, env=environment, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, stdin=subprocess.PIPE if stdin is not None or interrupt else subprocess.DEVNULL,
                               pass_fds=(pipe[1],) if pipe else ())
    if pipe:
        os.close(pipe[1])
    if interrupt:
        time.sleep(interrupt[1])
        process.send_signal(interrupt[0])
        process.wait(timeout=30)
    out, err = process.communicate(None if interrupt else stdin, timeout=60)
    events = b""
    if listen:
        reader.join(timeout=10)
        events = b"".join(received)
        listener.close()
        directory.cleanup()
    if pipe:
        with os.fdopen(pipe[0], "rb") as stream:
            events = stream.read()
    return process.returncode, normalize(out, work), normalize(err, work), normalize(events, work)


def run(binary, port, scenario, steps, options):
    with TemporaryDirectory() as directory:
        work = Path(directory).resolve()
        inputs(work)
        SCENARIO["name"] = scenario
        results = [execute(binary, port, scenario, step, work, **options) for step in steps]
        files = {str(p.relative_to(work)): describe(p, work) for p in sorted(work.rglob("*"))
                 if ".state" not in p.relative_to(work).parts and "Library" not in p.relative_to(work).parts}
        return results, files


def scenarios():
    modes = {"human": ([], {}), "agent": ([], {"env": {"AGENT": "1"}}), "json": (["--json"], {})}

    def every(name, *steps, scenario="match", **options):
        for mode, (flags, extra) in modes.items():
            merged = {**options, **extra, "env": {**options.get("env", {}), **extra.get("env", {})}}
            yield f"{name} [{mode}]", scenario, [[*flags, *step] for step in steps], merged

    yield from every("inspect", ["track", "inspect", AUDIO])
    yield from every("inspect partial", ["track", "inspect", "missing.flac", AUDIO, "broken.flac", "folder.flac"])
    yield from every("inspect stdin", ["track", "inspect", "-"], stdin=b"ignored.flac\n\n  DONE: Fixture input.flac\noutput: Ada - Second.flac\n")
    yield from every("inspect dash among files", ["track", "inspect", "-", AUDIO])
    yield from every("edit", [AUDIO, "--no-lookup", "--title", "-New", "--comment=", "--date", "2024-05", "-o", "edited"])
    yield from every("edit nothing", ["track", "update", AUDIO, "--no-lookup", "-o", "edited"])
    yield from every("edit all", [AUDIO, "--no-lookup", "--title", "T", "--artist", "A", "--album", "B", "--date", "2024",
                                  "--genre", "G", "--comment", "C", "--artwork", "cover.png", "-o", "edited"])
    yield from every("edit in place", [AUDIO, "--no-lookup", "--title", "Kept name", "--in-place"])
    yield from every("edit beside source", [AUDIO, "--no-lookup", "--title", "Beside"])
    yield from every("edit symlink", ["link.flac", "--no-lookup", "--title", "Linked", "-o", "edited"])
    yield from every("edit collision", [AUDIO, "--no-lookup", "-o", "edited"], [AUDIO, "--no-lookup", "-o", "edited"])
    yield from every("edit dry run", [AUDIO, "--no-lookup", "--title", "-preview", "--dry-run", "--artwork", "missing.png"])
    yield from every("edit failures", ["missing.flac", "noext", "broken.flac", "folder.flac", AUDIO, "--no-lookup", "-o", "edited"])
    yield from every("edit missing artwork", [AUDIO, "--no-lookup", "--artwork", "missing.png", "-o", "edited"])
    yield from every("embed", ["artwork", "embed", AUDIO, "--artwork", "cover.png", "-o", "art"])
    yield from every("embed url", ["artwork", "embed", AUDIO, "--artwork", "missing.png", "--url", "<root>/cover.png", "-o", "art"])
    yield from every("embed prepared", ["artwork", "embed", AUDIO, "--prepared-artwork", "--cover", "cover.png", "-o", "art"])
    yield from every("embed not an image", ["artwork", "embed", AUDIO, "--artwork", "broken.flac", "-o", "art"])
    yield from every("embed missing", ["artwork", "embed", AUDIO, "--artwork", "missing.png", "-o", "art"])
    yield from every("embed directory", ["artwork", "embed", AUDIO, "--artwork", "folder.flac", "-o", "art"])
    yield from every("embed without artwork", ["artwork", "embed", AUDIO, "Ada - Second.flac"])
    yield from every("bad date", [AUDIO, "Ada - Second.flac", "--no-lookup", "--date=2024-02-30"])
    yield from every("source url without lookup", [AUDIO, "--no-lookup", "--source-url="])
    yield from every("bad progress target", [AUDIO, "--progress-target", "nope"])
    yield from every("unreachable socket", [AUDIO, "--dry-run", "--progress-target", "unix:///nonexistent/socket"])
    yield from every("unreachable tcp", [AUDIO, "--dry-run", "--progress-target", "tcp://127.0.0.1:1"])
    yield from every("empty stdin", ["track", "update", "-"], stdin=b"")
    yield from every("blank arguments", ["track", "update", ""])
    yield from every("long stdin line", ["track", "inspect", "-"], stdin=b"a" * 70000)
    yield from every("binary stdin", ["track", "inspect", "-"], stdin=b"\xff\xfe\n")
    yield from every("preview", [AUDIO, "--dry-run"])
    yield from every("preview verbose", [AUDIO, "Ada - Second.flac", "--dry-run", "-v"])
    yield from every("update", [AUDIO, "-o", "tagged"])
    yield from every("update in place", [AUDIO, "--in-place"])
    yield from every("update overrides", [AUDIO, "--title", "Mine", "--comment", "My note", "--source-url", "https://example.invalid/x", "-o", "tagged"])
    yield from every("update cached", [AUDIO, "--dry-run"], [AUDIO, "--dry-run"])
    broken = {"TAG_TRACK_FIXTURE_COVER_URL": "<root>/broken.png"}
    yield from every("update broken cover", [AUDIO, "--artwork", "<root>/broken.png", "-o", "tagged"], scenario="no-match", env=broken)
    yield from every("no match", ["Ada - Second.flac", "-o", "tagged"], scenario="no-match")
    yield from every("unavailable", ["Ada - Second.flac", "-o", "tagged"], scenario="unavailable")
    yield from every("update failures", ["missing.flac", "noext", "broken.flac", AUDIO, "-o", "tagged"])
    yield from every("progress stderr", ["missing.flac", AUDIO, "--job-id", "job", "--progress-target", "stderr", "-v", "-o", "tagged"])
    yield from every("progress stdout", ["missing.flac", AUDIO, "--progress-target", "stdout", "-o", "tagged"])
    yield from every("progress environment", [AUDIO, "--dry-run"], env={"TAG_TRACK_PROGRESS_TARGET": "fd://2"})
    yield from every("progress fd", ["missing.flac", AUDIO, "--progress-target", "<fd>", "-o", "tagged"], fd=True)
    yield from every("progress socket", [AUDIO, "Ada - Second.flac", "--progress-socket", "<socket>", "-o", "tagged"], listen=True)
    yield from every("progress artwork", ["artwork", "embed", AUDIO, "--artwork", "cover.png", "--progress-target", "stderr", "-o", "art"])
    yield from every("progress no lookup", [AUDIO, "--no-lookup", "--dry-run", "--progress-target", "stderr"])
    yield from every("inspect with progress", ["track", "inspect", AUDIO, "--progress-target", "stderr"])
    yield from every("dependencies", ["dependencies", "check"])
    yield from every("dependencies nothing to install", ["deps", "install"])
    yield from every("dependencies unknown", ["deps", "install", "nope"])
    yield from every("tools missing", ["dependencies"], env={"PATH": "/nonexistent"})
    yield from every("tools missing for files", [AUDIO, "Ada - Second.flac"], env={"PATH": "/nonexistent"})
    yield from every("tools missing for inspect", ["track", "inspect", AUDIO], env={"PATH": "/nonexistent"})
    for name, number in (("interrupt", signal.SIGINT), ("terminate", signal.SIGTERM)):
        yield from every(f"{name} lookup", [AUDIO, "Ada - Second.flac", "--progress-target", "stderr", "-o", "tagged"],
                         scenario="delayed", interrupt=(number, 1.0))
        yield from every(f"{name} stdin", ["track", "inspect", "-"], interrupt=(number, 0.5))
        yield from every(f"{name} update stdin", ["track", "update", "-"], interrupt=(number, 0.5))


def main():
    original, port_binary = (os.path.abspath(p) for p in sys.argv[1:3])
    wanted = sys.argv[3] if len(sys.argv) > 3 else ""
    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        port = server.server_port
        server.root = f"http://127.0.0.1:{port}"
        with TemporaryDirectory() as directory:
            cover = Path(directory) / "cover.png"
            ffmpeg("-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", "-threads", "1", cover)
            server.cover = cover.read_bytes()
        Thread(target=server.serve_forever, daemon=True).start()
        total, failures = 0, []
        try:
            for name, scenario, steps, options in scenarios():
                if wanted not in name:
                    continue
                total += 1
                a = run(original, port, scenario, steps, options)
                b = run(port_binary, port, scenario, steps, options)
                if a != b:
                    failures.append((name, a, b))
        finally:
            server.shutdown()
    shown = int(os.environ.get("SHOW", "8"))
    for name, a, b in failures[:shown]:
        print(f"DIFF {name}")
        for index, (left, right) in enumerate(zip(a[0], b[0])):
            for label, x, y in zip(("status", "stdout", "stderr", "events"), left, right):
                if x != y:
                    print(f"  step {index} {label}\n    original {x!r}"[:700])
                    print(f"    port     {y!r}"[:700])
        for key in sorted(set(a[1]) | set(b[1])):
            if a[1].get(key) != b[1].get(key):
                print(f"  file {key!r}\n    original {a[1].get(key)!r}"[:700])
                print(f"    port     {b[1].get(key)!r}"[:700])
    for name, *_ in failures[shown:]:
        print(f"DIFF {name}")
    print(f"{total} runs, {len(failures)} differences")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
