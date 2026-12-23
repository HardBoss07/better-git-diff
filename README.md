# Better Git Diff CLI

A Rust-based command-line tool to generate clean, token-minimized, and customizable Git diffs for humans and AI workflows.
Supports presets (`--ai`, `--human`), automatic lockfile and binary filtering, opt-in commit metadata, native `git diff` flag passthrough, and direct export to text or Markdown files.

## Token Benchmark

![Token Usage Comparison](https://raw.githubusercontent.com/HardBoss07/better-git-diff/main/benchmark.svg)

Measured on an identical working-tree diff across all tracked files (`--all-files -d` included so both commands process the exact same file set):

- **Baseline:** `git diff` (1,390 lines | 53,677 chars)
- **Target:** `better-git-diff --ai --all-files -d` (1,018 lines | 42,779 chars)
- **Size Reduction:** -26.8% (-372) lines | -20.3% (-10,898) chars

| Model                                              | `git diff` | `better-git-diff` |         Improvement |
| :------------------------------------------------- | ---------: | ----------------: | ------------------: |
| GPT-6.1 Sol / Astra / Luna (`o200k_base`)          |     14,489 |            12,195 | **-15.8% (-2,294)** |
| GPT-4 / 3.5 (`cl100k_base`)                        |     14,493 |            12,219 | **-15.7% (-2,274)** |
| DeepSeek V4.1 Flash / V4 Pro                       |     15,530 |            13,142 | **-15.4% (-2,388)** |
| Qwen 3 / 3.8                                       |     14,787 |            12,577 | **-14.9% (-2,210)** |
| Mistral Large 4                                    |     14,556 |            12,773 | **-12.2% (-1,783)** |
| Gemini 3.8 Flash / 3.1 Pro _(proxy)_               |     18,147 |            15,340 | **-15.5% (-2,807)** |
| Claude Fable 5.1 / Opus 5.5 / Sonnet 5.5 _(proxy)_ |     15,337 |            12,223 | **-20.3% (-3,114)** |

### Option Comparison (Same Working Tree)

> **Note:** Rows without `--all-files` or `-d` omit lockfiles, binaries, and/or deleted file bodies rather than only compressing formatting. Their larger drops reflect content filtering, not purely lossless compression.

| Variant                               | Lines |  Chars | `o200k_base` |       vs `git diff` | Scope                             |
| :------------------------------------ | ----: | -----: | -----------: | ------------------: | :-------------------------------- |
| `git diff` (baseline)                 | 1,390 | 53,677 |       14,489 |            baseline | Raw Git baseline                  |
| `better-git-diff --ai --all-files -d` | 1,018 | 42,779 |       12,195 | **-15.8% (-2,294)** | Exact same file set (lossless)    |
| `better-git-diff --all-files`         |   797 | 33,746 |        9,199 | **-36.5% (-5,290)** | Omits deleted bodies              |
| `better-git-diff` (default)           |   647 | 28,605 |        7,725 | **-46.7% (-6,764)** | Omits lockfile, binary, deleted   |
| `better-git-diff -H`                  |   812 | 38,797 |       11,817 | **-18.4% (-2,672)** | Human preset; omits noise/deleted |
| `better-git-diff -H -u`               |   864 | 40,672 |       12,445 | **-14.1% (-2,044)** | Human + untracked files           |
| `better-git-diff -H -u -d`            | 1,217 | 57,594 |       17,985 | **+24.1% (+3,496)** | Human + untracked + deleted       |
| `better-git-diff --ai`                |   600 | 25,032 |        7,239 | **-50.0% (-7,250)** | AI preset; omits noise/deleted    |
| `better-git-diff --ai -u`             |   647 | 26,296 |        7,593 | **-47.6% (-6,896)** | AI + untracked files              |
| `better-git-diff --ai -u -d`          |   965 | 39,493 |       11,301 | **-22.0% (-3,188)** | AI + untracked + deleted          |

### Scenario Benchmark (`git diff` vs `better-git-diff --ai --all-files -d`)

| Scenario             | `git diff` (`o200k_base`) | `better-git-diff` (`o200k_base`) |         Improvement | When it applies                                                     |
| :------------------- | ------------------------: | -------------------------------: | ------------------: | :------------------------------------------------------------------ |
| **Large Refactor**   |                    14,489 |                           12,195 | **-15.8% (-2,294)** | Multi-file feature work with edits, deletions, and lockfile churn   |
| **Renames & Moves**  |                       416 |                              184 |   **-55.8% (-232)** | Directory reorganization via `git mv` with small edits              |
| **Init / New Files** |                     2,681 |                            2,196 |   **-18.1% (-485)** | Scaffolding new modules (omits redundant `+` prefix on added files) |

## Example Output

Default output (`better-git-diff`):

```text
src/parser.rs [M]
@142,145
-let raw = fetch_raw();
+let raw = fetch_clean_patch()?;

src/new_module.rs [A]
+pub fn run() -> bool {
+    true
+}

skipped: Cargo.lock
```

Human-readable preset (`better-git-diff -H`):

```text
=== src/parser.rs   [M] ===
    140 | fn parse() {
    141 |     init();
  - 142 |     let raw = fetch_raw();
  + 145 |     let raw = fetch_clean_patch()?;
    146 |     finish(raw);
    147 | }

Skipped 1 generated file: Cargo.lock (use --all-files to include)
```

AI-optimized preset (`better-git-diff --ai`):

```text
src/parser.rs[M]
@142,145
-	let raw = fetch_raw();
+	let raw = fetch_clean_patch()?;
src/new_module.rs[A]
pub fn run() -> bool {
	true
}
skip:Cargo.lock
```

## Building from Source

Requires Rust (2021 edition) and `git` available on `PATH`:

```bash
git clone https://github.com/HardBoss07/better-git-diff.git
cd better-git-diff
cargo install --path .
```

Or compile a standalone release binary without installing to Cargo's bin directory:

```bash
cargo build --release
```

The compiled executable will be located at `target/release/better-git-diff` (`target\release\better-git-diff` on Windows).

## Usage

```text
better-git-diff [OPTIONS] [PASSTHROUGH]...
```

- `[PASSTHROUGH]...`: Revision ranges (`HEAD~2..HEAD`), file or directory paths (`src/main.rs`), or native `git diff` flags (`--staged`, `-w`, `--stat`). Defaults to unstaged changes across the current Git repository.

## Options

| Option                    | Description                                 | Default / Base Value | Notes                                                                                             |
| ------------------------- | ------------------------------------------- | -------------------- | ------------------------------------------------------------------------------------------------- |
| `-o, --output [<PATH>]`   | Write output to a file instead of stdout    | `None`               | Defaults to `./diff.txt` when passed without a path; `.md` wraps diffs in fenced blocks           |
| `-H, --human`             | Human-readable terminal preset              | `false`              | Enables `-c 2` context, line-number gutters, and visual file/hunk dividers; conflicts with `--ai` |
| `--ai`                    | AI-optimized token-minimization preset      | `false`              | Lossless: strips empty lines, compresses indents, and omits redundant `+` on new files            |
| `-c, --context <N>`       | Lines of unchanged context around edits     | `0`                  | Defaults to `2` with `--human`, or `3` with `--raw`                                               |
| `-n, --line-numbers`      | Include per-line old/new line numbers       | `false`              | Enabled automatically by `--human`                                                                |
| `-a, --all`               | Include both staged and unstaged changes    | `false`              | Diffs the working tree directly against `HEAD`                                                    |
| `-u, --untracked`         | Include untracked working-tree files        | `false`              | By default, untracked files are ignored to match `git diff`                                       |
| `-d, --deleted`           | Include full contents of deleted files      | `false`              | By default, deleted file bodies are omitted                                                       |
| `--all-files`             | Include machine-generated and binary files  | `false`              | By default, lockfiles, minified bundles, sourcemaps, and binaries are skipped                     |
| `-e, --exclude <PATTERN>` | Additional file or glob patterns to exclude | `None`               | Repeatable (e.g., `-e "*.tmp" -e "dist/*"`)                                                       |
| `--headers`               | Include standard Git file headers           | `false`              | Emits `diff --git`, `index`, `---`, and `+++` lines                                               |
| `--hunks`                 | Include full `@@` hunk range headers        | `false`              | Replaces compact `@line` anchors with full Git hunk headers                                       |
| `--hash`                  | Include commit short hash                   | `false`              | Applies when diffing commits or revision ranges                                                   |
| `--author`                | Include commit author                       | `false`              | Applies when diffing commits or revision ranges                                                   |
| `--date`                  | Include commit date                         | `false`              | Applies when diffing commits or revision ranges                                                   |
| `--message`               | Include commit subject message              | `false`              | Applies when diffing commits or revision ranges                                                   |
| `--meta`                  | Include all commit metadata                 | `false`              | Shorthand for `--hash --author --date --message`                                                  |
| `--raw`                   | Full raw Git diff fidelity                  | `false`              | Enables `--headers --hunks -c 3 --all-files`                                                      |
| `--color`                 | Force ANSI color output                     | `false`              | Conflicts with `--no-color`; ignored when writing to `-o`                                         |
| `--no-color`              | Disable ANSI color output                   | `false`              | Also disabled automatically when stdout is piped or `NO_COLOR` is set                             |
| `-h, --help`              | Print help message                          | `-`                  | `-`                                                                                               |
| `-V, --version`           | Print version                               | `-`                  | `-`                                                                                               |

## Examples

Print a clean, zero-context diff of unstaged changes in the terminal:

```bash
better-git-diff
```

Diff a single file:

```bash
better-git-diff src/parser.rs
```

Use the human-readable preset with surrounding context and line-number gutters:

```bash
better-git-diff -H
```

Use the AI-optimized preset and write directly to `./diff.txt`:

```bash
better-git-diff --ai -o
```

Include both staged and unstaged changes plus untracked files, exported to Markdown:

```bash
better-git-diff -a -u -o review.md
```

Inspect a commit range with author, date, hash, and commit message:

```bash
better-git-diff --meta HEAD~2..HEAD
```

Include 3 lines of context and exclude temporary files:

```bash
better-git-diff -c 3 -e "*.tmp"
```

Reproduce standard `git diff` fidelity including lockfiles and full headers:

```bash
better-git-diff --raw
```

Pass native `git diff` flags through directly:

```bash
better-git-diff --staged -w
better-git-diff --stat
```

## Notes

- Machine-generated files (`Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `go.sum`, `*.min.js`, `*.min.css`, `*.map`, and binary files) are excluded by default unless `--all-files` is passed or the file path is explicitly specified on the command line.
- Untracked files are ignored by default to preserve `git diff` parity unless `-u` / `--untracked` is passed.
- ANSI color escape sequences are stripped automatically when piping output, setting `NO_COLOR`, or writing to a file via `-o` so downstream tools and LLMs never waste tokens parsing terminal codes.
- Exporting to a `.md` or `.markdown` target wraps each file's output in a Markdown heading and fenced `diff` block.
- Any revision ranges, file paths, or native `git diff` flags not claimed by `better-git-diff` are forwarded directly to `git --no-pager diff --no-color`.
- `SKILL.md` at the repository root is an Agent Skill that instructs AI coding agents to use `better-git-diff --ai -u` instead of `git diff`.

## License

This project is licensed under the MIT License.
