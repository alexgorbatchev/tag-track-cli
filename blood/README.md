# tag-track in Blood

The Blood CLI inspects audio, edits tags, identifies tracks with Shazam or a text lookup, and embeds artwork without transcoding the audio. It uses Blood 0.0.26 and pins its library dependencies in the checked-in lockfile.

```sh
just blood check
just blood build
blood/bin/tag-track track inspect "Track.flac"
blood/bin/tag-track track update --no-lookup --title "Title" --out-dir copies "Track.flac"
blood/bin/tag-track track update --dry-run "Track.flac"
blood/bin/tag-track artwork embed --prepared-artwork --artwork cover.png "Track.flac"
```

Inspection requires FFprobe. Tagging requires FFmpeg and FFprobe 4.4 or newer. Run `tag-track dependencies check` to see the detected versions, or `tag-track dependencies install` to install missing tools. Use `tag-track dependencies update` to upgrade the FFmpeg package. Ordinary runs check tools without installing them unless invoked with `--auto-install`.

The tagging library handles MP3, M4A, FLAC, Ogg Vorbis, and Opus. Supply regular files. Use `--no-lookup` for offline edits that retain the original filename. An HTTP(S) artwork argument still needs network access. `--prepared-artwork` embeds a JPEG or PNG at its existing dimensions. By default, lookup results can change the output filename. An existing destination with a different filename is preserved. With `--in-place`, a renamed source is removed after the tagged copy is saved. Use `--dry-run` with track updates to preview metadata without saving tags or downloading artwork.

Use `--json` for batch results and `--progress-target stderr` for separate NDJSON progress. Progress also supports stdout, Unix sockets, TCP, and inherited file descriptors. `AGENT=1` enables compact text output. Stdin accepts one filename per line, including `DONE:` and `output:` lines emitted by cooperating tools.

Metadata and artwork cache under `XDG_CACHE_HOME/tag-track` or `~/.cache/tag-track`. `--no-cache` disables both caches. `--refresh` fetches fresh metadata and remote artwork and updates the cached entries.

The smoke test uses Python 3, FFmpeg, and a loopback HTTP fixture. It verifies generated audio, recognition responses, and artwork without sending a live provider request. On Unix, SIGINT and SIGTERM interrupt pending stdin, audio subprocesses, and provider requests. The CLI exits 130, retains files that have already committed, and reports unfinished files once in the batch result. Interrupted tag writes discard their staging files. The same signals stop active dependency probes. A system package manager that has already started can finish under its existing timeout. The CLI then exits 130 without starting another dependency operation. The rewrite has no published self-update channel.
