#!/usr/bin/env bash
set -euo pipefail

binary="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
test_dir="$(cd "$(dirname "$0")" && pwd)"
python3 "$test_dir/cli-cancellation.py" "$binary"
fixture="$(mktemp -d)"
trap 'rm -r -- "$fixture"' EXIT
cd "$fixture"

ffmpeg -nostdin -v error -f lavfi -i 'sine=frequency=440:duration=1.2' \
    -metadata title=Original -metadata 'artist=Fixture Artist' -metadata album=Fixture \
    -metadata 'comment=Owner notes | Source: old | Metadata: stale | Fetched: 2000-01-01' \
    -metadata 'custom_field=preserve me' -c:a flac 'Fixture input.flac'
ffmpeg -nostdin -v error -f lavfi -i 'color=c=blue:s=320x180' -frames:v 1 -threads 1 cover.png

python3 - "$binary" <<'PY'
import concurrent.futures
import http.server
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import threading
import time

binary = sys.argv[1]
source = Path("Fixture input.flac")
source_bytes = source.read_bytes()
cover = Path("cover.png")
cache = Path("cache").resolve()
calls = []

class FixtureServer(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send_body(self, payload, content_type):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", "0")))
        calls.append(self.path)
        assert self.path == "/recognize", self.path
        root = f"http://127.0.0.1:{self.server.server_port}"
        payload = {
            "track": {
                "key": "12",
                "title": "Recognized Title",
                "subtitle": "Fixture Artist",
                "images": {"coverart": root + "/cover.png"},
                "sections": [{"metadata": [
                    {"title": "Album", "text": "Recognized Album"},
                    {"title": "Released", "text": "2024-04-05"},
                ]}],
            },
        }
        self.send_body(json.dumps(payload).encode(), "application/json")

    def do_GET(self):
        calls.append(self.path)
        if self.path == "/cover.png":
            self.send_body(cover.read_bytes(), "image/png")
        else:
            self.send_body(b'{"results":[],"recordings":[]}', "application/json")

def run(*args, stdin="", returncode=0, **kwargs):
    p = subprocess.run(
        [binary, *map(str, args)], input=stdin, text=True, capture_output=True,
        env=env, timeout=20, **kwargs,
    )
    assert p.returncode == returncode, (args, p.returncode, p.stdout, p.stderr)
    return p.stdout

def read_report(*args, **kwargs):
    return json.loads(run("--json", *args, **kwargs))

def packet_hash(path):
    result = subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-i", path, "-map", "0:a:0", "-c", "copy", "-f", "hash", "-"],
        check=True, capture_output=True,
    )
    return result.stdout

with http.server.ThreadingHTTPServer(("127.0.0.1", 0), FixtureServer) as server:
    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
        worker = pool.submit(server.serve_forever)
        try:
            root = f"http://127.0.0.1:{server.server_port}"
            env = dict(PATH=os.environ["PATH"], HOME=str(Path.cwd()),
                XDG_CACHE_HOME=str(cache), XDG_DATA_HOME=str(Path("data").resolve()), TAG_TRACK_SHAZAM_URL=root + "/recognize",
                TAG_TRACK_ITUNES_URL=root + "/itunes", TAG_TRACK_MUSICBRAINZ_URL=root + "/recording",
                TAG_TRACK_COVERS_URL=root, TAG_TRACK_ACOUSTID_URL=root + "/acoustid",
                ACOUSTID_CLIENT="", AGENT="1")
            assert run("--version").strip() == "1.6.0"
            assert "artwork" in run("--help") and "completion" in run("--help")
            assert read_report("deps", "check")["status"] == "success"

            if sys.platform in ("darwin", "linux"):
                tools = Path("stub-tools").resolve()
                tools.mkdir()
                args_log = tools / "package-arguments"
                manager = tools / ("brew" if sys.platform == "darwin" else "apt-get")
                manager.write_text('#!/bin/sh\nprintf "%s\\n" "$@" >> "$PACKAGE_ARGS_LOG"\n')
                manager.chmod(0o700)
                for executable in ("ffmpeg", "ffprobe"):
                    tool = tools / executable
                    tool.write_text(f"#!/bin/sh\nprintf '%s\\n' '{executable} version 6.1.2'\n")
                    tool.chmod(0o700)
                stub_env = dict(env, PATH=str(tools), PACKAGE_ARGS_LOG=str(args_log))
                check = subprocess.run([binary, "deps", "check", "--json"], env=stub_env,
                                       check=True, capture_output=True, text=True, timeout=5)
                assert json.loads(check.stdout)["status"] == "success" and not args_log.exists()
                update = subprocess.run([binary, "deps", "update", "--json"], env=stub_env,
                                        check=True, capture_output=True, text=True, timeout=5)
                assert [d["status"] for d in json.loads(update.stdout)["dependencies"]] == ["ready", "ready"]
                expected = ["upgrade", "ffmpeg"] if sys.platform == "darwin" else ["install", "--only-upgrade", "-y", "ffmpeg"]
                assert args_log.read_text().splitlines() == expected

            info = read_report("track", "inspect", "-",
                stdin=f"ignored.flac\nDONE: {source}\n")["results"][0]["inspection"]
            assert info["title"] == "Original" and info["channels"] == 1
            assert 1.19 < info["duration_seconds"] < 1.21 and info["duration"] > 0
            assert not info["has_artwork"] and info["raw_tags"]["custom_field"] == "preserve me", info
            assert not calls

            if sys.platform in ("darwin", "linux"):
                missing = subprocess.run([binary, "--json", "track", "inspect", "missing.flac",
                                          source, "absent.flac"], env=env, text=True, capture_output=True, timeout=15)
                assert missing.returncode == 1, missing
                results = json.loads(missing.stdout)["results"]
                assert [item["status"] for item in results] == ["error", "success", "error"]
                reason = "No such file or directory (os error 2)"
                assert results[0]["error"] == results[2]["error"] == reason, results
                assert missing.stderr == f"ERR: missing.flac: {reason}; absent.flac: {reason}\n", missing.stderr

                for target in ("stderr", "fd://2"):
                    stream = subprocess.run([binary, "--json", "track", "inspect", "missing.flac",
                                             "--progress-target", target], env=env, text=True,
                                            capture_output=True, timeout=15)
                    assert stream.returncode == 1, stream
                    events = [json.loads(line) for line in stream.stderr.splitlines()]
                    assert len(events) == 1 and events[0]["error"] == reason, events
                    assert json.loads(stream.stdout)["results"][0]["error"] == reason

            dry = read_report(source, "--no-lookup", "--title", "-preview",
                              "--dry-run", "--artwork", "missing.png")["results"][0]
            assert dry["dry_run"] and "output_file" not in dry and dry["metadata"]["title"] == "-preview", dry
            assert dry["metadata"]["source"] == "Existing tags", dry
            assert not calls and source.read_bytes() == source_bytes

            edited = read_report("track", "update", source, "--no-lookup", "--out-dir", "edited",
                                 "--title", "Edited", "--comment=")["results"][0]
            target = Path(edited["output_file"])
            assert target.name == source.name and edited["metadata"]["title"] == "Edited"
            assert packet_hash(target) == packet_hash(source)
            info = read_report("track", "inspect", target)["results"][0]["inspection"]
            assert info["title"] == "Edited" and info["artist"] == "Fixture Artist"
            assert "comment" not in info and info["raw_tags"]["custom_field"] == "preserve me"
            failed = read_report(source, "--no-lookup", "--out-dir", "edited", "--title", "Collision", returncode=1)
            assert "exists" in failed["results"][0]["error"], failed
            assert source.read_bytes() == source_bytes and not calls

            embedded = read_report("artwork", "embed", source, "--prepared-artwork", "--artwork", "missing.png", "--cover", cover,
                                   "--out-dir", "art")["results"][0]
            path = Path(embedded["output_file"])
            assert path.name == "Fixture Artist - Original.flac", path
            info = read_report("track", "inspect", path)["results"][0]["inspection"]
            assert (info["artwork_width"], info["artwork_height"], info["is_square_artwork"]) == (320, 180, False)
            image = subprocess.run(
                ["ffmpeg", "-nostdin", "-v", "error", "-i", path, "-map", "0:v:0", "-c", "copy", "-f", "image2pipe", "-"],
                check=True, capture_output=True,
            ).stdout
            assert image == cover.read_bytes()
            assert packet_hash(path) == packet_hash(source) and not calls

            read_fd, write_fd = os.pipe()
            try:
                preview = read_report(source, "--dry-run", "--job-id", "fixture", "--progress-target", f"fd://{write_fd}",
                                      pass_fds=(write_fd,))["results"][0]
            finally:
                os.close(write_fd)
                with os.fdopen(read_fd) as stream:
                    events = [json.loads(line) for line in stream]
            assert [e["type"] for e in events] == ["phase_start", "metadata_found", "complete"], events
            assert [e["sequence"] for e in events] == [1, 2, 3]
            assert all(e["job_id"] == "fixture" for e in events) and events[-1]["percent"] == 100
            assert preview["metadata"]["lookup"] == "audio" and preview["metadata"]["releaseDate"] == "2024-04-05", preview
            assert calls == ["/recognize"] and source.read_bytes() == source_bytes

            cached = read_report(source, "--dry-run")["results"][0]
            assert "[cached]" in cached["metadata"]["source"] and calls == ["/recognize"]

            tagged = read_report(source, "--refresh", "--in-place")["results"][0]
            path = Path(tagged["output_file"])
            assert not source.exists() and path.name == "Fixture Artist - Recognized Title.flac"
            info = read_report("track", "inspect", path)["results"][0]["inspection"]
            assert info["comment"].startswith("Owner notes | Source: local file | Metadata: Shazam API | Tagged: "), info
            assert "Fetched: 2000" not in info["comment"]
            assert info["has_artwork"] and info["is_square_artwork"]
            assert calls == ["/recognize", "/recognize", "/cover.png"], calls
            from_cache = read_report("artwork", "embed", path, "--url", root + "/cover.png",
                                     "--out-dir", "art")["results"][0]
            assert Path(from_cache["output_file"]).is_file(), from_cache
            assert calls == ["/recognize", "/recognize", "/cover.png"], calls

            partial = read_report("track", "inspect", "missing.flac", path, returncode=1)
            assert [result["status"] for result in partial["results"]] == ["error", "success"]
            assert partial["results"][0]["error"]
            invalid = read_report(path, "second.flac", "--no-lookup", "--date=2024-02-30", returncode=1)
            assert invalid == {"status": "error", "results": [
                {"input_file": str(file), "status": "error",
                 "error": 'date "2024-02-30" must be YYYY, YYYY-MM or YYYY-MM-DD'}
                for file in (path, "second.flac")
            ]}, invalid

            if os.name == "posix":
                for interruption in (signal.SIGINT, signal.SIGTERM):
                    with subprocess.Popen([binary, "--json", "track", "inspect", "-"], env=env,
                                          stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                          stderr=subprocess.PIPE, text=True) as p:
                        try:
                            time.sleep(0.2)
                            p.send_signal(interruption)
                            # Keep stdin open while the signal wakes the read loop.
                            assert p.wait(timeout=4) == 130
                            assert json.load(p.stdout) == {"status": "error", "results": [
                                {"input_file": "", "status": "error", "error": "Cancelled"}
                            ]}
                            assert p.stderr.read() == ""
                        finally:
                            if p.poll() is None:
                                p.kill()
        finally:
            server.shutdown()
            worker.result()
PY
