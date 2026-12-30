---
created_on: 2026-10-14 10:03
last_modified: 2026-12-29 15:59
status: current
---

## Files and identification

Inspect and tag MP3, FLAC, M4A, Ogg Vorbis, Opus, Speex, WAV, AIFF and ADTS AAC with FFmpeg/FFprobe 4.4+. Audio packets are copied without transcoding. Identification sends decoded fingerprints to Shazam and AcoustID, and recognized audio wins over the file name. Otherwise iTunes and MusicBrainz are searched with the file name or the `--artist` and `--title` hints: a result must match the known artist, or the exact title when no artist is known. Without a result, the file name is the identity (`Filename Fallback`), which is not cached; the JSON `lookup` field says whether nothing was found or a service could not answer. Search removes video IDs and normalizes Unicode hyphens.

Output is `<Artist> - <Title>.<ext>` with a lowercase extension, video IDs removed and unsafe characters replaced by `_`; without an artist it is the cleaned source name. Identification needs a UTF-8 file name; `--no-lookup` and artwork embedding accept native paths.

Absent tag values preserve existing tags. A nonempty title, album, artist, genre or date replaces the existing field, and an explicitly empty flag clears it. Custom fields and private frames stay. Without `--comment`, user text stays and is followed by ` | Source: <source-url or local file> | Metadata: <provider> | Tagged: <YYYY-MM-DD>`, replacing earlier generated provenance. Artwork-only editing preserves all other tags. Dates in ID3v2.3 tags cannot hold a month without a day, so MP3, WAV and AIFF store the year of a YYYY-MM date.

Covers become centered square 1400x1400 JPEG by default and replace every embedded picture. `artwork embed --prepared-artwork` embeds a JPEG or PNG without resizing or re-encoding. Both modes bound remote and local artwork to 20 MiB. In standard mode FFmpeg decodes formats other than JPEG, PNG and WebP. A requested cover that cannot be read fails the file. A provider's cover that cannot be read is a `WARN:` on stderr.

A dry run resolves metadata without opening artwork or writing output. A distinct existing target is never overwritten. Output defaults to the source directory; if the generated target matches the source, the source is atomically replaced and keeps its permissions. Use a separate out-dir to retain it. In-place source deletion occurs after atomic output commit.

Metadata and artwork cache under `$XDG_CACHE_HOME/tag-track` or the platform cache directory, keyed by audio content. Metadata is cached for seven days, recognition and artwork for thirty days. A cached identity's source ends in ` [cached]`. `--refresh` replaces entries without reading them; `--no-cache` bypasses reads and writes. Managed binaries use `$XDG_DATA_HOME/tag-track/bin` or the platform data directory. A satisfying tool on PATH is used first. Dependency installation uses the supported system package manager. Agent mode, `--json` and nonterminal stdin skip installation prompts; `--auto-install` supplies explicit consent. Installation is followed by verification.

## Provider fixtures

Live providers are the default. For offline evaluation, set `TAG_TRACK_FIXTURE` to one of the values below and `TAG_TRACK_FIXTURE_STATE` to an absolute writable directory. Tag Track creates the directory if needed. Use a fresh directory for each evaluation run and share it across child invocations within that run. The harness owns cleanup. Invalid settings fail update and embed preflight with exit 1. An explicit state directory or cover URL requires a scenario. Tag inspection uses the file alone.

| Scenario | Recognition behavior |
| --- | --- |
| `match` | Returns fixture metadata and a cover. |
| `no-match` | All provider searches miss. The normal filename fallback supplies the identity without a provider cover. |
| `delayed` | Returns the match after a two-second recognition response delay. The identify phase starts before the delay. |
| `unavailable` | Recognition always returns HTTP 503. The filename fallback supplies the identity and `lookup` is `failed`. |
| `transient-error-then-success` | Returns HTTP 503 once per state directory, records it atomically in `shazam-failed-once`, then returns the match on the recognition client's normal retry. |

Tag Track computes a real fingerprint and sends it to the loopback recognition endpoint. Fixture processing bypasses the live caches and uses loopback provider responses throughout. Existing progress, JSON, override, dry-run, and tag-writing rules apply. Set `NO_PROXY` to include `127.0.0.1` when an HTTP proxy is configured. Local artwork arguments work as usual. Remote artwork arguments in fixture mode must use the configured fixture cover URL.

The match is **Fixture Artist — Fixture Track**, album **Fixture Album**, genre **Electronic**, date **2020-02-03**, source **Shazam API**. Its raw cover is a 2×2 PNG with every pixel RGB `(37, 99, 191)`, SHA-256 `2f2aa9eb3491f24868db8c2e9ea55d933d3ef343307987cd10ca7e567b2906a2`. The standard writer embeds a 1400×1400 JPEG. Verify the embedded cover dimensions and decoded color with JPEG tolerance.

For standalone runs, Tag Track serves the PNG itself until the child exits. If a caller fetches the cover after a dry run, start a server before launching the caller and set `TAG_TRACK_FIXTURE_COVER_URL` to its `http://127.0.0.1:<port>/<path>` URL. Use an explicit non-default port and a path such as `/cover.png`. The URL must be free of credentials, fragments and Shazam size suffixes (`400x400cc.jpg`, `800x800cc.jpg`). Serve the exact PNG above without redirects and keep the server alive through review, save and verification. Tag Track returns that URL in the match and uses it for its regular artwork download during updates.

## Output and errors

Human full updates print `  - matched: "<artist> - <title>" (<album>, <year>)`, `  - source: <provider>` and `DONE: <path>`; `--no-lookup` prints `  - edited: <fields>` instead of the match. Dry runs print a preview ending in `[DRY RUN - file was not modified]`. Embedding prints `[OK] Artwork embedded: <path>`. A failed file prints `[ERROR] <operation> <path>: <error>`.

`AGENT=1`, `true` or `yes` prints `file`, `title`, `artist`, available `album` and `year`, `source` and `output` lines; a dry run prints every field with `cover_art` and `dry_run: true`; embedding prints `file`, `artwork`, `status: ok` and `output`. A failed file prints `file`, `status: error` and `error`. Inspection prints file/format/codec/duration/bitrate/sample_rate/channels, present tags, has_artwork and cover dimensions/square state when present. Dependency checks print `<name>: ok|fail (version <v>, min <v>)` or `<name>: missing`, then `status`.

`--json` prints one object. File commands print `{"status":"success|error","results":[...]}` with one result per input in order: `input_file`, `output_file` when written, `status` (`success` or `error`), `error`, `inspection` for inspect, `metadata` for update and embed, and `dry_run` when true. `metadata` holds title, artist, album, genre, releaseYear, source, fetchedAt (the year 1 when nothing was looked up) and available comment, releaseDate, coverArtUrl, audioSourceUrl and lookup. `lookup` is present after an identification: `audio` (the recording was recognized), `text` (a text search found the name), `no_match` (every usable service answered and none knows it) or `failed` (nothing was found and a service could not answer). The last two keep the file name as the identity. `inspection` holds path, filename, format, codec, duration (nanoseconds), duration_seconds, bit_rate_kbps, sample_rate_hz, channels, has_artwork, is_square_artwork and available title, artist, album, date, genre, comment, artwork_width, artwork_height and raw_tags (lowercase names of container and audio-stream tags). Failures before processing, such as missing inputs, tools or an unreachable progress target, are reported for every file. Dependency commands print `status` (`ok` or `error`), `dependencies` (name, minVersion, detectedVersion, installed, satisfied, error), `changed` and `error`. `self upgrade` prints `status` (`ok`, `current` or `error`), `version` and `error`.

JSON and progress paths keep filesystem values; text folds home paths to `~`. Human terminal progress uses stderr. Verbose mode prints processing paths and metadata providers on stderr, except with stdout/stderr event targets. The command's error prints once on stderr with `ERR:`. On the Blood branch, JSON inspection summarizes per-file errors on stderr unless stderr carries progress events. A no-lookup edit reports `Existing tags` as its metadata source. Batches continue after individual file failures and return failure while retaining successful outputs.

Exit 0 means success/help/version; exit 1 means execution, option, dependency, transport or batch failure; exit 130 means SIGINT/SIGTERM or operation cancellation. Command-line syntax errors use exit 2 and print no JSON. Cancellation stops pending stdin, subprocess and network work and reports the unfinished files. A failure after an output commit can leave that successful output in place; inspect it before retrying.

On the Blood branch, cancellation stops active dependency version probes. A system package manager
already running finishes under its existing time limit, then the command exits 130 before any further
probes or installs. Cancelled standalone dependency commands use the JSON error object with an empty
`results` array and `error: "Cancelled"`. The Blood branch has no published self-upgrade channel.

## Progress

Target precedence: `--progress-target`, then `--progress-socket`, then `TAG_TRACK_PROGRESS_TARGET`. An absent target emits no events. Targets accept stdout/stdout://, stderr/stderr://, inherited fd://N, unix://PATH or tcp://HOST:PORT. Bare paths starting /, ./ or ../, or ending .sock select Unix sockets; other bare values containing a colon select TCP. Unix sockets and descriptors need Unix. Designated inherited descriptors must not be concurrently written/reconfigured; nonblocking flags are restored after the final writer drops. TCP/Unix connection timeout is ten seconds. Transport errors fail the command and the remaining files. A stdout event target suppresses text results; a `--json` result follows the events. Event paths require UTF-8.

Each line is a JSON event: `job_id`, `sequence` from 1, `timestamp` UTC RFC3339, `type`, `phase`, `step`, `total_steps`, `percent`, optional `message`, optional `metadata`, optional `result`, optional `error`. `percent` is the share of finished files in the batch, 0 to 100, and never decreases. Types/phases are phase_start/identify, metadata_found/identify, artwork_downloaded/artwork, tagged/tag, complete/complete and error with the phase that failed. Metadata fields: title and artist, and available album, genre, release_date, release_year, cover_art_url, source. Complete result fields: path, status (`ok` or `dry_run`) and available title, artist, album, release_year, source. Dry runs omit artwork_downloaded and tagged events.

## Releases

`self upgrade` installs the latest release of `alexgorbatchev/tag-track-cli` from GitHub. Set `TAG_TRACK_RUST_RELEASE_BASE_URL`, `TAG_TRACK_RUST_RELEASE_OWNER` and `TAG_TRACK_RUST_RELEASE_REPO` together for another channel; a partial configuration is invalid. The base URL requires HTTPS, except HTTP loopback for local testing. The command checks the latest tag once, selects the current OS/architecture release archive and atomically replaces the running executable only for a newer version. Agent output is `upgrade: ok|current` and `version`.

`AGENT` selects output mode; PATH supplies external tools; XDG_DATA_HOME/XDG_CACHE_HOME override managed data/cache locations. The process uses the platform home-directory API for `~` expansion and display folding.
