---
created_on: 2026-10-14 10:03
last_modified: 2026-12-31 12:00
status: current
---

# tag-track

Native Blood CLI for audio identification, inspection and atomic tag/artwork editing. Written in Blood (toolchain `0.0.30`, pinned in `package.blood`) with library dependencies locked in the checked-in `package.lock`.

## Commands

- `just run -- --help` / `AGENT=1 just run -- --help`: build and run the CLI for human and agent help.
- `just test`: Blood unit tests on the native engine with runtime guards.
- `just typecheck`: `blood --frozen check`.
- `just lint`: `blood --frozen lint` (kept at zero findings).
- `just smoke`: build the binary and run the CLI smoke, self-update, fixture, spinner and shared-cache scripts.
- `just check`: typecheck, lint, unit tests and smoke tests.
- `just setup`: fetch and verify the locked Blood dependencies (`blood pkg fetch`).
- `just build`: executable at `bin/tag-track` (`blood --frozen build`).
- `just clean`: remove ignored build output and expired scratch (Git-config `.cleanup`).

Use Blood 0.0.30 (Clang 16+ for the native test engine), Just, FFmpeg/FFprobe 4.4+ and Python 3 for smoke tests. `BLOOD_TOOLCHAIN` must not be set to `local`. Releases target macOS arm64 and Linux x86_64 only. CI runs `just check` on both platforms. External dependencies are git-revision-pinned Blood packages in `package.blood` and `package.lock`.

## Contracts

- Keep the root file workflow and subject-first `track update`, `track inspect`, `artwork embed`, dependency management and self-update behavior grounded in the source commands. Command and argument parsing lives in `cli-command-kit`.
- Delegate recognition, provider searches, inspection, tag writing, cover encoding, cache and subprocess handling to `audio-metadata`; progress transport to `cli-event-stream`; dependency/release operations to `cli-deps`; formatting/help/skill and completion metadata to `cli-command-kit`. Keep this CLI's identification policy (`identify.blood`), event schema, overrides and provenance policy here.
- Edit tags through each format's native tag rather than a generic one, which drops Vorbis comments it does not know. Update every place a format stores an edited field: DESCRIPTION and YEAR comments, TXXX comment and year frames, RIFF INFO, AIFF text, ID3v1 and APE. An empty value removes the field.
- Recognized audio wins over the file name. Text search results need the known artist, or the exact title without one. Never cache the file-name fallback. Report how a lookup ended in the JSON `lookup` field: a service that could not answer is `failed`, never `no_match`. AcoustID refusing this application's key does not make a lookup `failed`, because trying again cannot help.
- Tag by copying native audio packets. Preserve unset tags and file permissions, normalize artwork to 1400×1400 JPEG by default, replace every embedded picture, commit atomically and refuse distinct destination collisions. A target matching the source is atomically replaced. Remove an in-place source only after its renamed output is committed. A failed batch returns nonzero even when earlier files succeeded. Explicitly prepared JPEG and PNG covers keep their dimensions. Compressed, encrypted and grouped ID3 frames keep their stored bytes when a file is rewritten as ID3v2.3.
- The default output is each source directory. `--out-dir .` is the process working directory. In-place output ignores `--out-dir`. Dry runs skip artwork reads and all audio writes.
- `--no-lookup` writes only the given tags, keeps the file name and uses no network. It conflicts with `--source-url`.
- An omitted `--comment` keeps user text and replaces generated provenance; a given one replaces the comment and an empty one clears it. Preserve a complete release date. `--refresh` replaces cache entries without reading them; `--no-cache` bypasses reads and writes.
- Keep the machine interface stable: `--json` field names and statuses, one result per file including preflight failures, flags before or after the command name, hyphen-leading and empty values. Engine runs `--progress-target URI --json track update ... -- FILE`.
- JSON and events carry real paths. Events carry `job_id`, `sequence` and a batch `percent` that never decreases.
- Use native paths for filesystem/process operations. Metadata searches require UTF-8 filenames; artwork embedding preserves native filenames. Machine JSON paths require UTF-8 when an event stream is configured.
- Input descriptors are designated for exclusive reads while an operation is active. Duplicate ownership, O_NONBLOCK restoration, cancellation and final drop must remain coupled.
- Print returned errors once from `main`, exit 130 for cancellation and 1 for execution, option and batch failures. Keep argument-validation exit codes (usage errors exit 2). Fold displayed home paths through the shared formatter, retaining native paths internally and in NDJSON.
- Keep event streams free of human output. Progress uses the common transport and the CLI-owned schema.
- Keep installation consent explicit: no prompts in agent mode or with nonterminal stdin. Verify dependencies after installation. Test installers in isolated directories; never invoke a host package manager from tests.
- Self-update defaults to the `alexgorbatchev/tag-track-cli` GitHub releases; the `TAG_TRACK_RUST_RELEASE_*` values select another channel. Keep the archive names `tag-track_<version>_<os>_<arch>` and `tag-track_<os>_<arch>`. The last Go revision is on the `go-legacy` branch. HTTP requests through the port need `curl`; redirects from HTTPS to HTTP are refused.

## Verification and boundaries

- Update `skills/tag-track/SKILL.md` and references in the same change as any command, argument, flag, type, default, environment, output or side effect. Maintain the live-interface drift test and metadata timestamps.
- For executable behavior changes, add or update meaningful behavioral tests: Blood `test "..."` blocks for logic and the Python smoke scripts for command-line behavior. Record genuine failing tests, implement, temporarily disable the implementation, verify failure, restore exactly and rerun.
- Use synthetic audio, local HTTP and isolated caches. Never run self-update against the live executable or the published channel. Isolate `XDG_CACHE_HOME` and `XDG_DATA_HOME` in tests that run the executable. Never make live recognition, cloud or package-install writes during tests.
- Store temporary fixtures/evidence in `.tmp/`. Keep runtime errors and generated files out of Git. Preserve source MIT attribution and direct dependency licenses.
- Persist only standing project rules here; update rules in place. Keep task history, progress, assignments and handoffs outside this file.
- Standing authorization covers publishing routine `v*` release tags and GitHub releases through `.github/workflows/release.yml` once required checks pass and the tag matches the package version. Honor explicit user holds, and ask before publishing packages, deployments, or releases outside that workflow.
