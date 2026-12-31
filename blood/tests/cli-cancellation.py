import http.server
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time

if os.name != "posix":
    sys.exit(0)

binary = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix="tag-track-cancel-") as tmp:
    root = Path(tmp)
    source = root / "fixture.flac"
    later = root / "later.flac"
    previous = root / "earlier.flac"
    out = root / "output"
    out.mkdir()
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                    "sine=frequency=440:duration=1.2", str(source)], check=True)
    original = source.read_bytes()
    later.write_bytes(original)
    previous.write_bytes(original)
    tools = root / "tools"
    tools.mkdir()
    stub = tools / "ffmpeg"
    marker = root / "active-pid"
    release_manager = root / "release-manager"
    attempted_install = root / "attempted-install"
    stub.write_text(f"""#!{sys.executable}
import os, pathlib, sys, time
if sys.argv[1:] == ["-version"]:
    if not os.environ.get("TAG_TRACK_TEST_DELAY_PROBE"):
        print("ffmpeg version 6.1.2")
        sys.exit(0)
    pathlib.Path({str(marker)!r}).write_text(str(os.getpid()))
    time.sleep(30)
    sys.exit(1)
if sys.argv[-1].endswith("/audio") and any(arg.endswith("/fixture.flac") for arg in sys.argv):
    pathlib.Path(sys.argv[-1].removeprefix("file:")).write_bytes(b"partial")
    pathlib.Path({str(marker)!r}).write_text(str(os.getpid()))
    time.sleep(45)
os.execv({shutil.which("ffmpeg")!r}, ["ffmpeg", *sys.argv[1:]])
""")
    stub.chmod(0o755)
    for name in ("brew", "apt-get", "pacman", "dnf"):
        manager = tools / name
        manager.write_text(f"""#!{sys.executable}
import os, pathlib, sys, time
pathlib.Path({str(attempted_install)!r}).touch()
if not os.environ.get("TAG_TRACK_TEST_DELAY_MANAGER"):
    sys.exit(1)
pathlib.Path({str(marker)!r}).write_text(str(os.getpid()))
deadline = time.monotonic() + 8
while time.monotonic() < deadline and not pathlib.Path({str(release_manager)!r}).exists():
    time.sleep(0.02)
sys.exit(0)
""")
        manager.chmod(0o755)
    env = {"PATH": f"{tools}{os.pathsep}{os.environ['PATH']}", "HOME": str(root),
           "XDG_CACHE_HOME": str(root / "cache"), "XDG_DATA_HOME": str(root / "data")}
    managed = root / "data" / "tag-track" / "bin"
    managed.mkdir(parents=True)
    fallback = root / "attempted-fallback"
    managed_probe = managed / "ffmpeg"
    managed_probe.write_text(f"""#!{sys.executable}
import pathlib
pathlib.Path({str(fallback)!r}).touch()
print("ffmpeg version 6.1.2")
""")
    managed_probe.chmod(0o755)
    curl = tools / "curl"
    curl.write_text(f"""#!{sys.executable}
import os, pathlib, sys
pathlib.Path({str(marker)!r}).write_text(str(os.getpid()))
os.execv({shutil.which("curl")!r}, ["curl", *sys.argv[1:]])
""")
    curl.chmod(0o755)
    request = threading.Event()
    request_done = threading.Event()
    paths = []

    class SlowProvider(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            paths.append(self.path)
            request.set()
            request_done.wait(10)

        def do_POST(self):
            self.rfile.read(int(self.headers.get("Content-Length", 0)))
            self.do_GET()

        def log_message(self, *_):
            pass

    def exists(pid):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        return True

    def cleanup_process(proc):
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        deadline = time.monotonic() + 0.25
        while time.monotonic() < deadline:
            proc.poll()
            try:
                os.killpg(proc.pid, 0)
            except ProcessLookupError:
                break
            time.sleep(0.02)
        else:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        proc.wait(timeout=3)
        proc.stdout.close()
        proc.stderr.close()

    def wait_for_marker(proc):
        until = time.monotonic() + 8
        while not marker.exists() or not marker.read_text():
            assert proc.poll() is None and time.monotonic() < until
            time.sleep(0.02)
        return int(marker.read_text())

    def check(args, interruption, expected, *, retained=(), endpoint=None, probe=False):
        reader, writer = socket.socketpair()
        with reader, writer:
            check_process(args, interruption, expected, retained, endpoint, probe, reader, writer)

    def check_process(args, interruption, expected, retained, endpoint, probe, reader, writer):
        child_env = dict(env, TAG_TRACK_TEST_DELAY_PROBE="1" if probe else "")
        fd = writer.fileno()
        progress_fd = (fd,) if retained else ()
        target = f"fd://{fd}" if progress_fd else "stderr"
        proc = subprocess.Popen([binary, "--json", "--progress-target", target, *args],
                                cwd=root, env=child_env, stdin=subprocess.DEVNULL, pass_fds=progress_fd,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        child = None
        try:
            child = wait_for_marker(proc)
            if endpoint:
                assert request.wait(8), "loopback request never arrived"
                assert paths == [endpoint], paths
            proc.send_signal(interruption)
            proc.wait(timeout=4)
            orphan = child is not None and exists(child)
            files = sorted(p.name for p in out.iterdir())
            assert (proc.returncode, orphan, files) == (130, False, sorted(retained)), (
                interruption.name, proc.returncode, orphan, files)
            stdout, stderr = proc.communicate(timeout=2)
            report = json.loads(stdout)
            assert report["status"] == "error", report
            message = "operation cancelled" if probe else "cancelled"
            assert [(Path(item["input_file"]).name, item["status"], item.get("error"))
                    for item in report["results"]] == expected, report
            lines = stderr.splitlines()
            assert lines[-1] == f"ERR: {message}", stderr
            stderr = "\n".join(lines[:-1])
            if progress_fd:
                assert not stderr, stderr
                assert os.get_blocking(fd), "progress descriptor retained O_NONBLOCK"
                writer.close()
                reader.settimeout(2)
                with reader.makefile("r") as stream:
                    progress = stream.read()
            else:
                progress = stderr
            events = [json.loads(line) for line in progress.splitlines()]
            assert [event["sequence"] for event in events] == list(range(1, len(events) + 1)), events
            percentages = [event["percent"] for event in events]
            assert percentages == sorted(percentages), events
            assert not attempted_install.exists() and not fallback.exists()
            if probe:
                assert not events, events
                assert source.read_bytes() == original and not list(out.iterdir())
                return
            # Progress gets one terminal event for each started file. The JSON
            # report also accounts for the files skipped after cancellation.
            completed = [Path(event["result"]["path"]).name for event in events if event["type"] == "complete"]
            assert completed == sorted(retained), events
            assert len([event for event in events if event["type"] == "error"]) == 1, events
            assert source.read_bytes() == original and later.read_bytes() == original
            assert sorted(entry.name for entry in root.glob(".audio-metadata-*")) == []
            if retained:
                tagged = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries",
                    "format_tags=title", "-of", "default=nw=1:nk=1", out / retained[0]], text=True)
                assert tagged.strip() == "Changed", tagged
        finally:
            cleanup_process(proc)

    def check_dependencies(action, interruption, *, manager=False):
        marker.unlink(missing_ok=True)
        attempted_install.unlink(missing_ok=True)
        release_manager.unlink(missing_ok=True)
        child_env = dict(env, PATH=str(tools), TAG_TRACK_TEST_DELAY_PROBE="1",
                         TAG_TRACK_TEST_DELAY_MANAGER="1" if manager else "")
        proc = subprocess.Popen([binary, "--json", "deps", action], cwd=root, env=child_env,
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True, start_new_session=True)
        child = None
        try:
            child = wait_for_marker(proc)
            proc.send_signal(interruption)
            if manager:
                # The manager owns the admitted transaction. Keep it blocked
                # long enough for the watcher to observe the signal.
                time.sleep(0.15)
                assert proc.poll() is None and exists(child), "admitted package manager was interrupted"
                release_manager.touch()
            proc.wait(timeout=4)
            assert (proc.returncode, exists(child)) == (130, False), (proc.returncode, exists(child))
            stdout, stderr = proc.communicate(timeout=2)
            assert (stdout, stderr) == ("", "ERR: operation cancelled\n"), (stdout, stderr)
            assert attempted_install.exists() == manager and not fallback.exists()
            if manager:
                assert marker.read_text() == str(child), "a version probe started after cancellation"
        finally:
            cleanup_process(proc)

    for interruption in (signal.SIGINT, signal.SIGTERM):
        check_dependencies("check", interruption)
        check_dependencies("install", interruption)
        check_dependencies("update", interruption, manager=True)
    attempted_install.unlink(missing_ok=True)

    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), SlowProvider) as server:
        base = f"http://127.0.0.1:{server.server_port}"
        env.update(TAG_TRACK_SHAZAM_URL=base + "/recognize", TAG_TRACK_ITUNES_URL=base + "/itunes",
                   TAG_TRACK_MUSICBRAINZ_URL=base + "/musicbrainz", TAG_TRACK_COVERS_URL=base,
                   TAG_TRACK_ACOUSTID_URL=base + "/acoustid", ACOUSTID_CLIENT="")
        marker.unlink(missing_ok=True)
        release_env = dict(env, TAG_TRACK_RUST_RELEASE_BASE_URL=base,
                           TAG_TRACK_RUST_RELEASE_OWNER="local", TAG_TRACK_RUST_RELEASE_REPO="fixture")
        upgrade = subprocess.run([binary, "--json", "self", "upgrade"], cwd=root, env=release_env,
                                 stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=5)
        assert upgrade.returncode == 1 and not marker.exists(), upgrade
        reason = "Self-update is unavailable in this build without a Blood release channel."
        assert json.loads(upgrade.stdout) == {"status": "error", "version": "1.6.0", "error": reason}, upgrade.stdout
        assert upgrade.stderr == f"ERR: {reason}\n", upgrade.stderr

        worker = threading.Thread(target=server.serve_forever)
        worker.start()
        cancelled = ("fixture.flac", "error", "cancelled")
        cases = [
            (["track", "update", "--no-lookup", "--title", "Changed", "--out-dir", out, previous, source, later],
             [("earlier.flac", "success", None), cancelled, ("later.flac", "error", "cancelled")],
             {"retained": ("earlier.flac",)}),
            (["track", "update", "--no-lookup", "--title", "Changed", "--in-place", source],
             [cancelled], {}),
            (["artwork", "embed", "--url", base + "/cover.png", "--out-dir", out, source],
             [cancelled], {"endpoint": "/cover.png"}),
            (["track", "update", "--dry-run", "--no-cache", source],
             [cancelled], {"endpoint": "/recognize"}),
            (["track", "update", "--no-lookup", "--auto-install", "--title", "Changed", "--out-dir", out, source],
             [("fixture.flac", "error", "operation cancelled")], {"probe": True}),
        ]
        try:
            for interruption in (signal.SIGINT, signal.SIGTERM):
                for args, expected, options in cases:
                    marker.unlink(missing_ok=True)
                    paths.clear()
                    request.clear()
                    request_done.clear()
                    try:
                        check(args, interruption, expected, **options)
                    finally:
                        request_done.set()
                        for filename in options.get("retained", ()):
                            (out / filename).unlink(missing_ok=True)
        finally:
            server.shutdown()
            worker.join()
