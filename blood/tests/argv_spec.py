import shutil
# No case may reach a network service, so both binaries run with networking denied where possible.
WRAP = [shutil.which("sandbox-exec"), "-p", "(version 1)(allow default)(deny network*)"] if shutil.which("sandbox-exec") else []
COMMANDS = [["track"], ["track", "update"], ["track", "inspect"], ["artwork"], ["artwork", "embed"],
            ["dependencies"], ["deps"], ["dependencies", "check"], ["deps", "check"], ["dependencies", "install"],
            ["deps", "add"], ["deps", "get"], ["dependencies", "update"], ["deps", "upgrade"], ["self"], ["self", "upgrade"],
            ["self", "update"], ["skill"], ["skill", "install"], ["completion"]]
# `--auto-install` is left out: without tools it would download releases.
FLAGS = ["--help", "-h", "--version", "--json", "-v", "--verbose", "--job-id", "--title", "--artist", "--album", "--date", "--genre",
         "--comment", "--no-lookup", "--dry-run", "--in-place", "--out-dir", "--refresh", "--no-cache", "--source-url", "--artwork",
         "--url", "--prepared-artwork", "--progress-target", "--progress-socket", "--json=1", "--title=", "--date=2024-13",
         "--jso", "-x", "-V", "-vv", "-ox", "-o"]
WORDS = ["a", "b", "", "-", "--", "x y", "track", "update", "inspect", "2024", "2024-02-30", "stdout", "stderr", "fd://2",
         "unix:///nope", "tcp://x", "https://example.invalid/a", "ftp://x/y", "ffmpeg", "ffprobe", "nope"]
FIXED = [a.split(" ") for a in [
    "track help", "track help help", "help track help", "track help update", "artwork help embed", "dependencies help",
    "dependencies help nope", "deps help install", "skill help", "self help", "help help track", "help track inspect", "help deps add",
    "a track", "-- track", "--json", "--json track", "--json track update", "--json track inspect", "--json a", "a b", "--json a b",
    "--no-lookup a", "--no-lookup --source-url x a", "--date x a", "--date x --json a b", "--source-url x --no-lookup a",
    "artwork embed a", "artwork embed a --json", "artwork embed --url x a", "artwork embed --url x --artwork y a",
    "track inspect a", "track inspect a --json", "--progress-target x a", "--progress-target x --json a", "--progress-socket /nope a",
    "--version track x", "--version --bogus", "--bogus --version", "--version completion bash", "completion bash --version",
    "skill --bogus", "skill install", "dependencies install nope", "dependencies install nope --json", "dependencies check --json",
    "dependencies --json", "self upgrade --json", "-", "--json -", "", "--json ",
]]

def DELIBERATE(port):
    """There is no Blood release channel to upgrade from."""
    return any(b"without a Blood release channel" in text for text in port[1:3])
