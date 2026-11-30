`tag-track` identifies music, inspects existing tags and embeds square artwork for local audio collections. It writes tagged audio without transcoding and supports both terminal use and file pipelines.

# What It Does

- **Identify tracks:** Match audio fingerprints and filename hints with music metadata providers.
- **Edit tags safely:** Apply artist, title, album, release date, genre and provenance overrides to atomic output copies.
- **Embed artwork:** Normalize local or downloaded cover art to 1400×1400 JPEG while preserving other tags.
- **Inspect files:** Read audio properties, tags and artwork dimensions without modifying the file.

# How It Works

- Give `tag-track` one or more audio files, or pipe paths from `fetch-track`.
- Preview metadata with `--dry-run`, then save tagged copies with `--out-dir` or replace sources with `--in-place`.
- Use `artwork embed` when only the cover needs editing, and `track inspect` to check the result.

# How it Really Works

- Recognition sends audio fingerprints to Shazam and AcoustID. When neither knows the audio, iTunes and MusicBrainz are searched with the file name or the `--artist` and `--title` hints. A search result must match the known artist; without one, its title must match exactly. The last resort is the file name itself.
- MP3, FLAC, M4A, Ogg Vorbis, Opus, Speex, WAV, AIFF and ADTS AAC packets are copied without transcoding. Only the edited tags change: other tags, custom fields and private frames stay. Tags no provider knows keep their current values. A new cover replaces every embedded picture.
- Output is named `<Artist> - <Title>.<ext>` in the source directory, with video IDs and unsafe characters removed. When that name is the source, it is replaced atomically; a different existing file is never overwritten. Use a separate `--out-dir` to retain the original. `--in-place` removes a renamed source after its output is committed.
- `--no-lookup` skips identification and the network: only the tags given as flags are written, an empty value clears a tag, and the file name stays.
- An omitted `--comment` keeps your text and refreshes the generated provenance after it. `--comment` replaces the whole comment, and `--comment ""` clears it.
- Metadata and artwork cache under `$XDG_CACHE_HOME/tag-track` or the platform cache directory. `--refresh` looks everything up again and replaces the cached entries; `--no-cache` neither reads nor writes. Dry runs identify tracks but skip image reads and audio writes.
- Human output prints `DONE:` paths, `AGENT=1` prints compact fields, and `--json` prints one object with a result per file. Optional NDJSON progress supports sockets, inherited descriptors, stdout and stderr. A failed batch exits nonzero and retains earlier successful outputs; cancellation exits 130.

# Installation

Download the archive for your platform from [GitHub Releases](https://github.com/alexgorbatchev/tag-track-cli/releases) and put the `tag-track` executable on `PATH`. Releases cover Linux, macOS and Windows on amd64 and arm64. Contributor build instructions are in [AGENTS.md](AGENTS.md).

# Setup

- [FFmpeg and FFprobe](https://ffmpeg.org/download.html) 4.4 or later provide audio decoding and inspection. Check with `tag-track dependencies check`; `dependencies install` installs missing tools through the supported system package manager.
- Audio identification and remote artwork need network access to their providers.

# Quick Start

```sh
tag-track track inspect 'Music/Artist - Song.flac'
tag-track 'Music/Artist - Song.flac' --dry-run
tag-track 'Music/Artist - Song.flac' --out-dir tagged --comment 'My source note'
tag-track 'Music/Artist - Song.flac' --no-lookup --title 'Song (Extended Mix)'
tag-track artwork embed 'Music/Artist - Song.flac' --artwork cover.png --in-place
fetch-track 'Artist - Song' --skip-metadata --out-dir downloads | tag-track --out-dir tagged
```

Sample Output from a matching track:

```text
  - matched: "Artist - Song" (Album, 2024)
  - source: Shazam API
DONE: tagged/Artist - Song.flac
```

# Options & Flags

Global options:

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--version` | | `false` | Print the raw version. |
| `--json` | | `false` | Print one structured result; diagnostics stay on stderr. |
| `--job-id ID` | | Generated | Job ID in progress events. |
| `--verbose` | `-v` | `false` | Print processing paths and metadata providers on stderr; disable the spinner. |
| `--auto-install` | | `false` | Authorize installing missing or outdated audio tools. |
| `--help` | `-h` | `false` | Show command help. |

`tag-track [FILE...]` and `tag-track track update [FILE...]`:

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--out-dir DIRECTORY` | `-o` | Source directory | Save tagged copies here. |
| `--in-place` | `-i` | `false` | Write beside each source and remove a renamed source; overrides out-dir. |
| `--refresh` | | `false` | Look up again and replace cached results. |
| `--no-cache` | | `false` | Neither read nor write caches, also with refresh. |
| `--no-lookup` | | `false` | Write only the tags given as flags; conflicts with `--source-url`. |
| `--dry-run` | | `false` | Preview metadata without artwork or audio writes. |
| `--artist VALUE` | | Unset | Override artist and search hint. |
| `--title VALUE` | | Unset | Override title and search hint. |
| `--album VALUE` | | Unset | Override album. |
| `--date VALUE` | | Unset | Override YYYY, YYYY-MM or YYYY-MM-DD release date. |
| `--genre VALUE` | | Unset | Override genre. |
| `--comment VALUE` | | Kept, with provenance | Replace the comment; an empty value clears it. |
| `--source-url VALUE` | | Local file | Record a source in provenance. |
| `--artwork VALUE` | | Provider artwork | Local image path or HTTP(S) URL; a requested cover must succeed. |
| `--progress-target URI` | | Unset | Send NDJSON to stdout, stderr, fd://N, unix://PATH or tcp://HOST:PORT. |
| `--progress-socket PATH` | | Unset | Target used if progress-target is absent. |

`tag-track artwork embed [FILE...]`:

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--artwork IMAGE` | | Required unless URL | Embed a local image or HTTP(S) image URL. |
| `--url URL` | | Required unless artwork | Same as artwork; the last one given is used. |
| `--out-dir DIRECTORY` | `-o` | Source directory | Save copies here. |
| `--in-place` | `-i` | `false` | Write beside the source and remove a renamed source. |

# Pipelines and Automation

Supply one path per stdin line, or pipe `DONE: <path>` / `output: <path>` results. A sole `-` selects stdin. Result-prefixed paths take precedence over surrounding log lines. `AGENT=1 tag-track skill` prints the skill installation instruction offline. `tag-track completion SHELL` prints a completion script.

`TAG_TRACK_PROGRESS_TARGET` supplies a default NDJSON destination. Designated inherited descriptors must have exclusive writers while in use. Event output to stdout suppresses text results; a `--json` result still follows the events. JSON and events carry real paths, and text folds the home directory to `~`. See the [usage skill](skills/tag-track/SKILL.md) for complete event, environment and error contracts.

`self upgrade` installs the latest GitHub release. Another channel requires all of `TAG_TRACK_RUST_RELEASE_BASE_URL`, `TAG_TRACK_RUST_RELEASE_OWNER` and `TAG_TRACK_RUST_RELEASE_REPO`; HTTPS is required except for loopback HTTP testing.

# Go Implementation

Versions up to 1.2.0 were written in Go. The last Go revision is on the `go-legacy` branch.

# License

[MIT](LICENSE), copyright 2026 Alex Gorbatchev.
