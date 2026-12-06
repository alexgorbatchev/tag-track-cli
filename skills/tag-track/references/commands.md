---
created_on: 2026-10-14 10:03
last_modified: 2026-12-05 18:31
status: current
---

## Commands

| Usage | Behavior |
| :--- | :--- |
| `tag-track [FILE...]` | Identify and tag audio; default output is each source directory. |
| `tag-track track` | Print track command help; `tag-track artwork` and `tag-track self` do the same for theirs. |
| `tag-track track update [FILE...]` | Same full identification/tag workflow. |
| `tag-track track inspect [FILE...]` | Read tags, technical audio properties and cover dimensions. |
| `tag-track artwork embed [FILE...] --artwork IMAGE` | Embed a local image or HTTP(S) image while preserving existing tags. |
| `tag-track artwork embed [FILE...] --url URL` | Same as `--artwork`. One of them is required; the last one given is used. |
| `tag-track dependencies` | Alias `deps`. Check both audio tools. |
| `tag-track dependencies check` | Check installed ffmpeg and ffprobe against minimum 4.4. |
| `tag-track dependencies install [DEPENDENCY...]` | Install named `ffmpeg`/`ffprobe`, or missing/outdated tools when names are omitted. Aliases `add`, `get`. |
| `tag-track dependencies update [DEPENDENCY...]` | Update named `ffmpeg`/`ffprobe`, or both when names are omitted. Alias `upgrade`. |
| `tag-track self upgrade` | Install the latest published release. Alias `update`. |
| `tag-track skill` | Print the Skills CLI installation command and canonical source skill URL verbatim, offline. |
| `tag-track help [COMMAND...]` | Print help for an optional command path. |
| `tag-track track help [COMMAND...]` | Print track command help. |
| `tag-track artwork help [COMMAND...]` | Print artwork command help. |
| `tag-track dependencies help [COMMAND...]` | Print dependency command help. |
| `tag-track self help [COMMAND...]` | Print self command help. |

`[FILE]...` is a native filesystem path, repeatable. `[DEPENDENCY]...` is repeatable string, accepted values `ffmpeg`, `ffprobe`. `COMMAND` is an optional variadic command path. No files plus nonterminal stdin reads lines until EOF; no paths after parsing prints the command's help, or fails with `--json`. Flags may also precede the command name, values may be empty or start with a hyphen, and the last repetition of a flag wins. `~` and `~/` expand using the platform home directory. Input is bounded to 8 MiB total and 64 KiB per nonempty line, UTF-8. If any result-prefixed paths occur, other log/plain lines are ignored. Empty result lines are ignored.

## Global flags

| Flag | Type/default | Meaning |
| :--- | :--- | :--- |
| `--version` | bool, false | Print raw version and newline. |
| `--json` | bool, false | Print one JSON result on stdout; diagnostics go to stderr. |
| `--job-id ID` | string, generated | Job ID in progress events. |
| `--verbose`, `-v` | bool, false | Print processing paths and metadata providers on stderr; disable the spinner. |
| `--auto-install` | bool, false | Authorize installing missing/outdated audio tools. |
| `--help`, `-h` | bool, false | Print command help. |

## Root and `track update` flags

| Flag | Type/default | Meaning |
| :--- | :--- | :--- |
| `--out-dir DIRECTORY`, `-o` | path, unset | Output directory; effective default each source directory. Relative paths use the current working directory. |
| `--in-place`, `-i` | bool, false | Write in the source directory and remove a renamed source after commit; takes precedence over out-dir. |
| `--refresh` | bool, false | Skip cache reads and replace cached metadata, recognition and artwork. |
| `--no-cache` | bool, false | Skip cache reads and writes, also with `--refresh`. |
| `--no-lookup` | bool, false | Skip identification and network lookups. Write only the tag flags that were given, where an empty value clears the tag, and keep every other tag, the comment, the cover unless `--artwork` replaces it, and the file name. Results report `Existing tags`. Combining it with `--source-url` fails every file. |
| `--dry-run` | bool, false | Resolve/preview metadata, skip artwork and audio writes. |
| `--artist VALUE` | string, unset | Override artist and identification hint. |
| `--title VALUE` | string, unset | Override title and identification hint. |
| `--album VALUE` | string, unset | Override album. |
| `--date VALUE` | string, unset | Override release date, YYYY, YYYY-MM or YYYY-MM-DD; empty clears it. |
| `--genre VALUE` | string, unset | Override genre. |
| `--comment VALUE` | string, unset | Replace the whole comment; empty clears it. Omitted keeps user text and refreshes generated provenance. |
| `--source-url VALUE` | string, unset | Record the source in provenance. |
| `--artwork IMAGE` | string, unset | Local image path or HTTP(S) image URL. Hidden alias `--cover`. |
| `--progress-target URI` | string, unset | NDJSON target: stdout, stderr, fd://N, unix://PATH or tcp://HOST:PORT. |
| `--progress-socket PATH` | string, unset | Progress target if progress-target is absent. |

## `artwork embed` flags

`--artwork IMAGE` is string, unset, and `--url URL` is string, unset: local image or HTTP(S) URL. One is required and the last one given is used. `--out-dir DIRECTORY`, `-o` is path, unset: each source directory effectively. `--in-place`, `-i` is bool, false: write in the source directory and remove a renamed source, ignoring out-dir. `--prepared-artwork` is bool, false: embed a prepared JPEG or PNG using its existing dimensions. Global flags and `--help`, `-h` apply.
