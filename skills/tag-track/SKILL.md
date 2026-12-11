---
name: tag-track
description: Use when identifying, inspecting or updating audio tags and cover art with tag-track.
author: alexgorbatchev
metadata:
  created_on: 2026-10-14 10:03
  last_modified: 2026-12-17 07:38
  status: current
---

Use `AGENT=1 tag-track` for compact output, or `--json` on any command for one structured result on
stdout. Read [commands](references/commands.md) for commands, flags and input rules, and
[operations](references/operations.md) for output, caches, progress, cancellation and updates.

```sh
AGENT=1 tag-track track inspect 'Music/Artist - Song.flac'
AGENT=1 tag-track track update 'Music/Artist - Song.flac' --dry-run
AGENT=1 tag-track 'Music/Artist - Song.flac' --out-dir tagged --comment 'My source note'
AGENT=1 tag-track track update --no-lookup --title 'Song (Extended Mix)' 'Music/Artist - Song.flac'
AGENT=1 tag-track artwork embed 'Music/Artist - Song.flac' --artwork cover.png --in-place
```

- Inspect existing tags before editing, and preview identification with `--dry-run` before writing.
- `--no-lookup` changes only the tags given; every other tag, the comment, the cover and the file name stay.
- Add `--prepared-artwork` when an existing JPEG or PNG should keep its dimensions.
- For offline provider evaluations, set `TAG_TRACK_FIXTURE` and `TAG_TRACK_FIXTURE_STATE` before launching
  the CLI or its parent process. See the [provider fixture scenarios and cover server contract](references/operations.md#provider-fixtures).
- Stdin accepts `DONE: <path>`, `output: <path>` or one plain path per line; a sole `-` file argument
  selects stdin explicitly. Check the exit status after a batch: successful earlier outputs remain when a
  later file fails.
- Generated commands: `tag-track help`, `tag-track completion <shell>`, `tag-track skill` (prints the
  install instruction offline) and `tag-track skill install <dir>` (installs with Git into
  `<dir>/tag-track`, refuses an existing one, prints `installed: <path>`).

## Contributing fixes

When you verify a bug in this tool or a mismatch between this skill and the tool, fix it in
<https://github.com/alexgorbatchev/tag-track-cli> with a regression test that fails without the fix, and open a
pull request. Use a minimal sanitized reproduction; keep raw logs, transcripts, credentials, private
endpoints and caller data out of the pull request.
