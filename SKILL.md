---
name: better-git-diff
description: "Use whenever about to run git diff or inspect unstaged, staged, untracked, or ref-range changes, review edits before committing, or generate a token-efficient diff.txt. Always use better-git-diff instead of regular git diff. Do not use for reading unchanged files or outside a git repository."
---

# Better Git Diff

## Mandatory rule

Agents MUST ALWAYS run `better-git-diff --ai -u` instead of regular `git diff` whenever inspecting repository changes. On Windows, `better-git-diff.exe` works if the bare name does not resolve. Always include `-u` with `--ai` so untracked files are never missed.

To write the diff to a file for a review or commit workflow:

```bash
better-git-diff --ai -u -o diff.txt
```

`-o` is optional and is not for routine inline inspection. It writes only to the file, prints `Wrote diff to <path>` to stderr, and prints nothing to stdout. Bare `-o` defaults to `./diff.txt`; pass the path explicitly when clarity matters.

## Fallback to git diff

Use raw `git diff` ONLY when one of these is true:

- The binary is still unavailable after a single check of `./target/release/better-git-diff` (or `.exe` on Windows).
- A user or tool strictly requires a standard unified patch, such as input for `git apply` or a `.patch` file.
- The requested diff mode is confirmed unsupported by `better-git-diff`.

Do not switch to `git diff` voluntarily, and do not retry the same failing command.

## What --ai and -u do

`--ai` is a token-minimization preset:

- Defaults to 0 context lines; `-c N` overrides it.
- Removes blank lines, trims trailing whitespace, and converts leading space indentation to tabs.
- Omits the `+` prefix on every line of an added file.
- Removes blank separators between files and renders headers as `path[M]` with no space before the status badge.
- Skips generated files and binaries by default: lockfiles, `*.min.js`, `*.min.css`, `*.map`, `*.tsbuildinfo`, and similar.
- Does not enable full Git headers or hunk headers. Add `--headers`, `--hunks`, or `--raw` when those are needed.
- Conflicts with `-H` / `--human`.

`-u` / `--untracked`:

- Adds untracked, non-ignored files listed by `git ls-files --others --exclude-standard`.
- Renders untracked text files as `[A]` with all lines; untracked binaries appear as `[B]` unless filtered.
- Respects path arguments and `.gitignore`.
- Is off by default, matching `git diff`.
- Applies to every non-log diff, including `--staged` and ref ranges. Omit `-u` when strictly staged or strictly historical output is required.
- Does not append untracked files in `--meta` log mode.

## git diff replacements

| git diff command | Use instead |
| --- | --- |
| `git diff` | `better-git-diff --ai -u` |
| `git diff --staged` / `--cached` | `better-git-diff --ai -u --staged` (drop `-u` for strictly staged) |
| `git diff HEAD` | `better-git-diff --ai -u -a` |
| `git diff <commit>` | `better-git-diff --ai -u <commit>` |
| `git diff A..B` | `better-git-diff --ai -u A..B` |
| `git diff <file>` | `better-git-diff --ai -u <file>` |
| `git diff -- <path>` | `better-git-diff --ai -u -- <path>` |
| `git diff -U5` | `better-git-diff --ai -u -c 5` |
| `git diff -w` | `better-git-diff --ai -u -w` |
| `git diff` including lockfiles | `better-git-diff --ai -u --all-files` |
| `git diff A..B` with metadata | `better-git-diff --ai --meta A..B` |
| `git diff --stat` | `better-git-diff --stat` |
| `git diff --name-only` | `better-git-diff --name-only` |
| `git diff --name-status` | `better-git-diff --name-status` |

Summary flags (`--stat`, `--numstat`, `--shortstat`, `--dirstat`, `--summary`, `--name-only`, `--name-status`, `--check`) are forwarded to Git as raw passthrough output. `--ai` and `-u` do not reshape them.

Not supported: `git diff --no-index` outside a git repository, and standard unified patches for `git apply` or `.patch` files. `--raw` here means full-fidelity compact output, not Git's `--raw` format. Use raw `git diff` for those cases.

## Reading the output

- File header: `path[STATUS]` in `--ai` mode, for example `src/parser.rs[M]`. Renames render as `old -> new`.
- Status badges: `[M]` modified, `[A]` added, `[D]` deleted, `[R 90%]` renamed, `[C]` copied, `[T]` type changed, `[B]` binary.
- Hunk marker: `@N` when old and new start lines match, otherwise `@OLD,NEW`. Full `@@ ... @@` headers appear only with `--hunks` or `--raw`. Added files have no hunk marker.
- Lines: `-` is a deletion, `+` is an addition, and a leading space is context. With `--ai`, added files have no `+` prefix because every line is new.
- `skip:path1,path2` lists files removed by the generated/binary filter. Inspect one by naming it explicitly, or include all with `--all-files`.
- `Working tree clean.` means no diff and no skipped files were found.
- `--meta` prints `hash|author|date|message` above the diff in `--ai` mode.
- ANSI color is disabled automatically when output is piped or written with `-o`.

## Install globally

Copy this file into a global skills directory so every agent session discovers it:

```bash
mkdir -p ~/.config/opencode/skills/better-git-diff
cp SKILL.md ~/.config/opencode/skills/better-git-diff/SKILL.md
```

On this Windows machine that path is `C:\Users\matte\.config\opencode\skills\better-git-diff\SKILL.md`. The generic Agent Skills location `~/.agents/skills/better-git-diff/SKILL.md` also works. Keep LF line endings and UTF-8 without BOM so strict YAML frontmatter parsers load it.
