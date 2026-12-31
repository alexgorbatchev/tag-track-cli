# tag-track in Blood

The Blood CLI inspects audio, edits tags, identifies tracks with Shazam or a text lookup, and embeds artwork without transcoding the audio. It uses Blood 0.0.28 and pins its library dependencies in the checked-in lockfile. Commands, flags, help, output, exit codes and progress events follow the Rust `tag-track`.

```sh
just blood check
just blood build
blood/bin/tag-track track inspect "Track.flac"
blood/bin/tag-track track update --no-lookup --title "Title" --out-dir copies "Track.flac"
blood/bin/tag-track track update --dry-run "Track.flac"
blood/bin/tag-track artwork embed --prepared-artwork --artwork cover.png "Track.flac"
```

Inspection requires FFprobe. Tagging requires FFmpeg and FFprobe 4.4 or newer; FFmpeg decodes audio for recognition and converts artwork, while tags are written natively. Run `tag-track dependencies check` to see the detected versions, or `tag-track dependencies install` to install missing tools. Use `tag-track dependencies update` to reinstall or upgrade the FFmpeg package. An interactive run offers to install missing tools; other runs install them only with `--auto-install`. `tag-track self upgrade` installs the latest published release.

The tagging library handles MP3, MP4/M4A, AAC, FLAC, Ogg (Vorbis, Opus, Speex), WAV and AIFF. Supply regular files. Use `--no-lookup` for offline edits that retain the original filename. An HTTP(S) artwork argument still needs network access. `--prepared-artwork` embeds a JPEG or PNG at its existing dimensions. By default, lookup results can change the output filename. An existing destination with a different filename is preserved. With `--in-place`, a renamed source is removed after the tagged copy is saved. Use `--dry-run` with track updates to preview metadata without saving tags or downloading artwork.

Use `--json` for batch results and `--progress-target stderr` for separate NDJSON progress. Progress also supports stdout, Unix sockets, TCP, and inherited file descriptors. `AGENT=1` enables compact text output. Stdin accepts one filename per line, including `DONE:` and `output:` lines emitted by cooperating tools.

Metadata and artwork cache under `XDG_CACHE_HOME/tag-track`, or the platform cache directory (`~/Library/Caches/tag-track` on macOS, `~/.cache/tag-track` on Linux). `--no-cache` disables both caches. `--refresh` fetches fresh metadata and remote artwork and updates the cached entries.

The smoke test uses Python 3, FFmpeg, and a loopback HTTP fixture. It verifies generated audio, recognition responses, and artwork without sending a live provider request. To compare the port with a built Rust binary, run `TAG_TRACK_RUST_CLI=/absolute/path/to/tag-track just blood check`; the comparison runs both over generated audio with networking limited to loopback. On Unix, SIGINT and SIGTERM interrupt pending stdin, audio subprocesses, and provider requests. The CLI exits 130, retains files that have already committed, and reports unfinished files once in the batch result. Interrupted tag writes discard their staging files. The same signals stop active dependency probes. They also stop a running system package manager, and no further dependency operation starts.

## Differences from the Rust CLI

- Tag values written to a file match the Rust CLI. The order of tag frames and blocks, padding sizes, and the bytes of re-encoded JPEG covers can differ.
- Compressed, encrypted and grouped ID3 frames keep their stored bytes when a
  file is rewritten as ID3v2.3, where the Rust CLI corrupts some of them or
  refuses to write the file.
- A damaged file can be reported with different wording.
- Control characters in printed tag values are replaced with spaces, so a file cannot send escape sequences to the terminal.
- Redirects from HTTPS to HTTP are refused.
- HTTP requests need `curl`.
- `self upgrade` installs whatever the release repository publishes. No release pipeline publishes Blood builds yet.
