#!/usr/bin/env python3
"""Self-update, evaluation fixtures, the install prompt and dependency commands.

Run for the Blood build and, when named, compared with the released one. Updates
use a loopback release stub on throwaway copies, providers are the built-in
fixtures, and package managers are scripts that only record their arguments.
"""
import contextlib
import http.server
import io
import json
import os
from pathlib import Path
import re
import select
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
import threading
import time

NEW_VERSION = "99.0.0"
REPLACEMENT = b"#!/bin/sh\necho replaced\n"
ANSI = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")


class Releases(http.server.BaseHTTPRequestHandler):
    tag = f"v{NEW_VERSION}"
    missing = ""
    requests: list

    def respond(self, body):
        self.requests.append(self.path)
        if self.path.endswith("/releases/latest") and self.missing != "latest":
            self.send_response(302)
            self.send_header("Location", self.path.replace("/releases/latest", f"/releases/tag/{self.tag}"))
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        data = b""
        status = 404
        if "/releases/download/" in self.path and self.missing != "asset":
            archive = io.BytesIO()
            with tarfile.open(fileobj=archive, mode="w:gz") as tar:
                info = tarfile.TarInfo("tag-track" if self.missing != "binary" else "other")
                info.size, info.mode = len(REPLACEMENT), 0o755
                tar.addfile(info, io.BytesIO(REPLACEMENT))
            data, status = archive.getvalue(), 200
        elif "/releases/tag/" in self.path:
            status = 200
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        if body:
            self.wfile.write(data)

    def do_GET(self):
        self.respond(True)

    def do_HEAD(self):
        self.respond(False)

    def log_message(self, *_):
        pass


def upgrade(binary, root, base, flags, variables=None):
    home = Path(tempfile.mkdtemp(dir=root))
    installed = home / "tag-track"
    shutil.copy2(binary, installed)
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "AGENT": "0",
           "TAG_TRACK_RUST_RELEASE_BASE_URL": base, "TAG_TRACK_RUST_RELEASE_OWNER": "owner",
           "TAG_TRACK_RUST_RELEASE_REPO": "repo", **(variables or {})}
    env = {key: value for key, value in env.items() if value is not None}
    result = subprocess.run([installed, *flags], env=env, capture_output=True, text=True, timeout=60)
    after = installed.read_bytes()
    state = "replaced" if after == REPLACEMENT else "kept" if after == Path(binary).read_bytes() else "damaged"
    return result.returncode, result.stdout, result.stderr, state


def check_updates(root, binaries):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Releases)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    version = subprocess.run([binaries[0], "--version"], capture_output=True, text=True, check=True).stdout.strip()
    cases = [("newer", f"v{NEW_VERSION}", "", base, None, "replaced"),
             ("current", f"v{version}", "", base, None, "kept"),
             ("no release", f"v{NEW_VERSION}", "latest", base, None, "kept"),
             ("no asset", f"v{NEW_VERSION}", "asset", base, None, "kept"),
             ("no binary", f"v{NEW_VERSION}", "binary", base, None, "kept"),
             ("remote http", f"v{NEW_VERSION}", "", "http://example.invalid", None, "kept"),
             ("partial source", f"v{NEW_VERSION}", "", base, {"TAG_TRACK_RUST_RELEASE_REPO": None}, "kept")]
    try:
        for name, tag, missing, source, variables, expected in cases:
            for flags in (["self", "upgrade"], ["self", "upgrade", "--json"]):
                seen = []
                for binary in binaries:
                    Releases.tag, Releases.missing, Releases.requests = tag, missing, []
                    code, out, err, state = upgrade(binary, root, source, flags, variables)
                    assert state == expected, (name, binary, code, out, err)
                    seen.append((code, out, err, Releases.requests))
                assert seen[0] == seen[-1], (name, flags, seen)
                assert (seen[0][0] == 0) == (name in ("newer", "current")), (name, seen[0])
    finally:
        server.shutdown()
        server.server_close()
    return len(cases) * 2


def terminal(command, env, cwd, keys, marker):
    """Run on its own terminal, type `keys` once `marker` shows, and return the text."""
    master, slave = os.openpty()
    with subprocess.Popen(command, env=env, cwd=cwd, stdin=slave, stdout=slave, stderr=slave,
                          start_new_session=True, preexec_fn=lambda: os.login_tty(os.dup(0))) as child:
        os.close(slave)
        seen, sent, deadline = b"", False, time.monotonic() + 20
        try:
            while time.monotonic() < deadline:
                if select.select([master], [], [], 0.05)[0]:
                    try:
                        chunk = os.read(master, 4096)
                    except OSError:
                        break
                    if not chunk:
                        break
                    seen += chunk
                elif child.poll() is not None:
                    break
                if not sent and marker in ANSI.sub(b"", seen):
                    time.sleep(0.2)
                    for key in keys:
                        os.write(master, key)
                        time.sleep(0.15)
                    sent = True
            child.wait(timeout=5)
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait()
            os.close(master)
    assert sent, (command, seen)
    return child.returncode, ANSI.sub(b"", seen).decode().replace("\r", "")


def fixture(root, name, body):
    path = root / name
    path.write_text("#!/bin/sh\n" + body)
    path.chmod(0o755)


def clean_env(home, **variables):
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "XDG_CACHE_HOME": str(home / "cache"), "AGENT": "0"}
    env.update({key: value for key, value in variables.items() if value is not None})
    return env


def normalized(text, home):
    text = text.replace(str(home.resolve()), "H").replace(str(home), "H")
    text = re.sub(r"127\.0\.0\.1:\d+", "127.0.0.1:P", text)
    return re.sub(r"\d{4}-\d\d-\d\dT[\d:.]+Z|\d{4}-\d\d-\d\d(?= *$)", "NOW", text, flags=re.M)


def check_fixtures(root, binaries):
    source = root / "source.mp3"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=417:duration=1", source], check=True)
    cases = [(scenario, ["track", "update", *flags])
             for scenario in ("match", "no-match", "delayed", "transient-error-then-success", "unavailable", "surprise")
             for flags in (["--json"], ["--dry-run"])]
    cases += [("match", ["track", "update", "--artwork", "https://example.invalid/cover.png"])]
    for scenario, flags in cases:
        seen = []
        for binary in binaries:
            home = Path(tempfile.mkdtemp(dir=root))
            (home / "state").mkdir()
            track = home / "Artist - Song.mp3"
            shutil.copy(source, track)
            env = clean_env(home, TAG_TRACK_FIXTURE=scenario, TAG_TRACK_FIXTURE_STATE=str(home / "state"))
            result = subprocess.run([binary, *flags, track], env=env, capture_output=True, text=True, timeout=60)
            names = sorted(path.name for path in home.iterdir() if path.suffix == ".mp3")
            seen.append((result.returncode, normalized(result.stdout, home), normalized(result.stderr, home), names))
        assert seen[0] == seen[-1], (scenario, flags, seen)
        code, out, _, names = seen[0]
        if "--artwork" in flags:
            assert code == 1 and "fixture mode accepts" in seen[0][2], seen[0]
        elif scenario in ("match", "delayed", "transient-error-then-success"):
            assert code == 0 and "Fixture Track" in out, (scenario, seen[0])
            assert ("Fixture Artist - Fixture Track.mp3" in names) == ("--dry-run" not in flags), (scenario, names)
        else:
            assert "Fixture Track" not in out, (scenario, seen[0])
    return len(cases)


def tools(root, name, versions):
    """Audio tools and package managers that record how they were called."""
    directory = root / name
    directory.mkdir(exist_ok=True)
    for tool, version in versions.items():
        fixture(directory, tool, f'echo "{tool} version {version}"\n')
    for manager in ("brew", "apt-get"):
        fixture(directory, manager, f'printf "%s\\n" "$*" >> "{directory}/calls"\n')
    return directory


def check_dependencies(root, binaries):
    install = "install ffmpeg" if sys.platform == "darwin" else "install -y ffmpeg"
    for action in ("update", "install"):
        for flags in ([], ["--json"], ["ffmpeg"]):
            seen = []
            for index, binary in enumerate(binaries):
                directory = tools(root, f"deps-{action}-{len(flags)}-{''.join(flags)}-{index}",
                                  {"ffmpeg": "7.1", "ffprobe": "7.1"})
                home = Path(tempfile.mkdtemp(dir=root))
                env = clean_env(home, PATH=f"{directory}:/usr/bin:/bin")
                result = subprocess.run([binary, "dependencies", action, *flags], env=env,
                                        capture_output=True, text=True, timeout=60)
                calls = directory / "calls"
                text = result.stdout.replace(str(directory.resolve()), "T").replace(str(directory), "T")
                seen.append((result.returncode, text, result.stderr, calls.read_text() if calls.exists() else ""))
            assert seen[0] == seen[-1], (action, flags, seen)
            if action == "update":
                assert set(seen[0][3].splitlines()) == {install}, (flags, seen[0])
    return 6


def check_prompt(root, binaries):
    for index, binary in enumerate(binaries):
        for keys, accepted in (([b"n"], False), ([b"\r"], True), ([b"y"], True)):
            directory = tools(root, f"prompt-{index}-{keys[0].hex()}", {"ffmpeg": "3.0", "ffprobe": "3.0"})
            home = Path(tempfile.mkdtemp(dir=root))
            track = home / "a.mp3"
            track.write_bytes(b"x")
            env = clean_env(home, PATH=f"{directory}:/usr/bin:/bin", TERM="xterm")
            code, text = terminal([binary, "track", "inspect", track], env, home, keys,
                                  b"Install them?")
            assert code == 1 and "[Y/n]" in text, (binary, keys, code, text)
            assert (directory / "calls").exists() == accepted, (binary, keys, text)
    return len(binaries) * 3


def main():
    binaries = [Path(path).resolve() for path in sys.argv[1:]]
    with tempfile.TemporaryDirectory(prefix="tag-track-parity-") as temporary:
        root = Path(temporary)
        cases = (check_updates(root, binaries) + check_fixtures(root, binaries)
                 + check_dependencies(root, binaries) + check_prompt(root, binaries))
    print(f"release, fixture, dependency and prompt: {cases} cases, {len(binaries)} binaries")


if __name__ == "__main__":
    main()
