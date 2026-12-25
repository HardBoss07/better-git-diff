use crate::cli::{FormatOptions, OutputPreset};
use crate::diff_algo::try_inline_replace;
use crate::model::{
    CommitMeta, CommitSection, DiffDocument, DiffLine, FileDiff, FileStatus, LineKind, SkippedEntry,
};
use std::borrow::Cow;
use std::fmt::Write;

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const CYAN: &str = "\x1b[36m";
const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const YELLOW: &str = "\x1b[33m";

pub struct RenderConfig {
    pub use_color: bool,
    pub markdown: bool,
}

pub fn render_document(doc: &DiffDocument, opts: &FormatOptions, cfg: &RenderConfig) -> String {
    let mut out = String::new();
    let mut first_section = true;
    let is_ai = opts.preset == OutputPreset::Ai;

    for commit in &doc.commits {
        if !first_section && !is_ai {
            out.push('\n');
        }
        first_section = false;
        render_commit(&mut out, commit, opts, cfg);
    }

    out
}

fn render_commit(
    out: &mut String,
    commit: &CommitSection,
    opts: &FormatOptions,
    cfg: &RenderConfig,
) {
    let is_ai = opts.preset == OutputPreset::Ai;
    let mut first_block = true;
    let root = commit.root_prefix.as_deref();

    if let Some(meta) = &commit.meta {
        if let Some(header) = format_commit_meta(meta, opts, cfg) {
            first_block = false;
            out.push_str(&header);
            out.push('\n');
        }
    }

    if is_ai {
        if let Some(prefix) = root {
            let _ = writeln!(out, "root {}", prefix.trim_end_matches('/'));
            first_block = false;
        }
        if !commit.defs.is_empty() {
            for def in &commit.defs {
                let _ = writeln!(out, "${} {} -> {}", def.id, def.old, def.new);
            }
            first_block = false;
        }
    }

    for mv in &commit.dir_moves {
        if !first_block && !is_ai {
            out.push('\n');
        }
        first_block = false;
        let old_d = strip_root(&mv.old_dir, root);
        let new_d = strip_root(&mv.new_dir, root);
        let line = if is_ai {
            format!("MV {old_d} -> {new_d} ({})", mv.file_count)
        } else {
            format!("Moved {old_d} -> {new_d} ({} files)", mv.file_count)
        };
        write_colored_line(out, &line, CYAN, cfg.use_color);
    }

    for del in &commit.dir_deletes {
        if !first_block && !is_ai {
            out.push('\n');
        }
        first_block = false;
        let d = strip_root(&del.dir, root);
        let line = if is_ai {
            format!("D {d} ({} files, -{}L)", del.file_count, del.total_lines)
        } else {
            format!(
                "Deleted {d} ({} files, -{} lines)",
                del.file_count, del.total_lines
            )
        };
        write_colored_line(out, &line, RED, cfg.use_color);
    }

    for file in &commit.files {
        if !first_block && !is_ai {
            out.push('\n');
        }
        first_block = false;
        render_file(out, file, opts, cfg, root);
    }

    for del in &commit.deleted_files {
        if !first_block && !is_ai {
            out.push('\n');
        }
        first_block = false;
        let p = strip_root(&del.path, root);
        let line = match opts.preset {
            OutputPreset::Ai => {
                if del.lines > 0 {
                    format!("D {p} (-{}L)", del.lines)
                } else {
                    format!("D {p}")
                }
            }
            OutputPreset::Human => {
                format!("Deleted {p} (-{} lines; use -d to include)", del.lines)
            }
            OutputPreset::Default => format!("deleted: {p} (-{}L)", del.lines),
        };
        write_colored_line(out, &line, RED, cfg.use_color);
    }

    for skipped in &commit.skipped_files {
        if !first_block && !is_ai {
            out.push('\n');
        }
        first_block = false;
        let line = format_skipped_entry(skipped, root, opts.preset);
        write_colored_line(out, &line, DIM, cfg.use_color);
    }
}

fn format_skipped_entry(entry: &SkippedEntry, root: Option<&str>, preset: OutputPreset) -> String {
    let p = strip_root(&entry.path, root);
    let total = entry.total_changes();
    match preset {
        OutputPreset::Ai => {
            if total > 0 {
                format!("skip {p} {total}changes")
            } else if let Some(bytes) = entry.size_bytes {
                format!("skip {p} {} {}B", entry.reason.label(), bytes)
            } else {
                format!("skip {p} {}", entry.reason.label())
            }
        }
        OutputPreset::Human => {
            if total > 0 {
                format!(
                    "Skipped {p} ({}, {total} changes; use --all-files to include)",
                    entry.reason.label()
                )
            } else {
                format!(
                    "Skipped {p} ({}; use --all-files to include)",
                    entry.reason.label()
                )
            }
        }
        OutputPreset::Default => {
            if total > 0 {
                format!("skipped: {p} ({total} changes)")
            } else {
                format!("skipped: {p} ({})", entry.reason.label())
            }
        }
    }
}

fn format_commit_meta(
    meta: &CommitMeta,
    opts: &FormatOptions,
    cfg: &RenderConfig,
) -> Option<String> {
    let mut parts = Vec::new();
    if opts.show_hash && !meta.hash.is_empty() {
        parts.push(meta.hash.clone());
    }
    if opts.show_author && !meta.author.is_empty() {
        parts.push(meta.author.clone());
    }
    if opts.show_date && !meta.date.is_empty() {
        parts.push(meta.date.clone());
    }
    if opts.show_message && !meta.message.is_empty() {
        parts.push(meta.message.clone());
    }

    if parts.is_empty() {
        return None;
    }

    let sep = if opts.preset == OutputPreset::Ai {
        "|"
    } else {
        " | "
    };
    let joined = parts.join(sep);

    if cfg.markdown {
        Some(format!("### {joined}"))
    } else if cfg.use_color {
        Some(format!("{BOLD}{YELLOW}{joined}{RESET}"))
    } else {
        Some(joined)
    }
}

fn render_file(
    out: &mut String,
    file: &FileDiff,
    opts: &FormatOptions,
    cfg: &RenderConfig,
    root: Option<&str>,
) {
    let is_human = opts.preset == OutputPreset::Human;
    let is_ai = opts.preset == OutputPreset::Ai;
    let disp_path = format_file_path(file, root);

    // Compact one-line statuses with no hunks.
    if file.hunks.is_empty() && !opts.show_headers && !cfg.markdown {
        match &file.status {
            FileStatus::FormatOnly => {
                let msg = if is_ai {
                    format!("FMT {disp_path}")
                } else {
                    format!("{disp_path} [FMT whitespace only]")
                };
                write_colored_line(out, &msg, DIM, cfg.use_color);
                return;
            }
            FileStatus::EolOnly(eol) => {
                let msg = if is_ai {
                    format!("EOL {disp_path} {}", eol.label())
                } else {
                    format!("{disp_path} [EOL {}]", eol.label())
                };
                write_colored_line(out, &msg, DIM, cfg.use_color);
                return;
            }
            FileStatus::Renamed(Some(100)) | FileStatus::Copied(Some(100)) => {
                let msg = format!("{} {disp_path}", file.status.ai_badge());
                write_colored_line(out, &msg, CYAN, cfg.use_color);
                return;
            }
            _ if file.is_mode_only() => {
                if let Some(m) = file.mode_summary() {
                    let msg = if is_ai {
                        format!("CHMOD {m} {disp_path}")
                    } else {
                        format!("{disp_path} [mode {m}]")
                    };
                    write_colored_line(out, &msg, YELLOW, cfg.use_color);
                    return;
                }
            }
            _ => {}
        }
    }

    let title = if is_human {
        format!("{disp_path}   [{}]", file.status.badge())
    } else if is_ai {
        if file.status == FileStatus::Modified {
            disp_path
        } else {
            format!("{} {disp_path}", file.status.ai_badge())
        }
    } else {
        format!("{disp_path} [{}]", file.status.badge())
    };

    if cfg.markdown {
        let _ = writeln!(out, "## {title}");
        if file.hunks.is_empty() && !opts.show_headers {
            return;
        }
        let _ = writeln!(out, "```diff");
    } else if is_human {
        if cfg.use_color {
            let _ = writeln!(out, "{BOLD}{CYAN}=== {title} ==={RESET}");
        } else {
            let _ = writeln!(out, "=== {title} ===");
        }
    } else if cfg.use_color {
        let _ = writeln!(out, "{BOLD}{CYAN}{title}{RESET}");
    } else {
        let _ = writeln!(out, "{title}");
    }

    if opts.show_headers {
        for h in &file.raw_headers {
            write_colored_line(out, h, DIM, cfg.use_color);
        }
    }

    let num_width = if opts.show_line_numbers {
        file.max_line_number().max(1).to_string().len()
    } else {
        0
    };

    let omit_plus_prefix = is_ai && file.status == FileStatus::Added;
    let single_hunk_at_start =
        file.hunks.len() == 1 && file.hunks[0].old_start == 1 && file.hunks[0].new_start == 1;

    for (idx, hunk) in file.hunks.iter().enumerate() {
        if opts.show_hunks {
            write_colored_line(out, &hunk.header, CYAN, cfg.use_color);
        } else if is_human {
            if idx > 0 {
                if cfg.use_color {
                    let _ = writeln!(out, "  {DIM}---{RESET}");
                } else {
                    let _ = writeln!(out, "  ---");
                }
            }
        } else if file.status != FileStatus::Added && !(is_ai && single_hunk_at_start) {
            let mut anchor = if hunk.old_start == hunk.new_start {
                format!("@{}", hunk.new_start)
            } else {
                format!("@{},{}", hunk.old_start, hunk.new_start)
            };
            if !is_ai {
                if let Some(scope) = &hunk.scope {
                    anchor.push(' ');
                    anchor.push_str(scope);
                }
            }
            write_colored_line(out, &anchor, CYAN, cfg.use_color);
        }

        if is_ai && !opts.show_line_numbers && !omit_plus_prefix && !hunk.is_combined {
            render_hunk_lines_ai(out, &hunk.lines, cfg);
        } else {
            for line in &hunk.lines {
                render_line(out, line, opts, cfg, num_width, omit_plus_prefix);
            }
        }
    }

    if cfg.markdown {
        let _ = writeln!(out, "```");
    }
}

fn render_hunk_lines_ai(out: &mut String, lines: &[DiffLine], cfg: &RenderConfig) {
    let mut i = 0;
    while i < lines.len() {
        let curr = &lines[i];
        if curr.kind == LineKind::NoNewline {
            i += 1;
            continue;
        }
        if let LineKind::DefRef(id) = curr.kind {
            let s = format!("${id}");
            write_colored_line(out, &s, YELLOW, cfg.use_color);
            i += 1;
            continue;
        }
        if curr.content.trim().is_empty() {
            i += 1;
            continue;
        }

        // Pair adjacent single deletion + addition when inline `old -> new` is shorter.
        if curr.kind == LineKind::Deletion && i + 1 < lines.len() {
            let next = &lines[i + 1];
            let next_is_single_add = next.kind == LineKind::Addition
                && !next.content.trim().is_empty()
                && lines
                    .get(i + 2)
                    .is_none_or(|l| l.kind != LineKind::Addition);
            if next_is_single_add {
                let old_c = compress_ai_line(&curr.content);
                let new_c = compress_ai_line(&next.content);
                if let Some(inline) = try_inline_replace(&old_c, &new_c) {
                    write_colored_line(out, &inline, YELLOW, cfg.use_color);
                    i += 2;
                    continue;
                }
            }
        }

        // Grouped block encoding for runs of 4+ additions or deletions.
        if matches!(curr.kind, LineKind::Addition | LineKind::Deletion) {
            let kind = curr.kind;
            let mut run = Vec::new();
            let mut j = i;
            while j < lines.len() && lines[j].kind == kind {
                if !lines[j].content.trim().is_empty() {
                    run.push(compress_ai_line(&lines[j].content));
                }
                j += 1;
            }
            if run.len() >= 4 {
                let (marker, color) = if kind == LineKind::Addition {
                    ("+", GREEN)
                } else {
                    ("-", RED)
                };
                write_colored_line(out, marker, color, cfg.use_color);
                for text in run {
                    write_colored_line(out, &text, color, cfg.use_color);
                }
                i = j;
                continue;
            }
        }

        let content = compress_ai_line(&curr.content);
        let (sigil, color) = match curr.kind {
            LineKind::Addition => ('+', GREEN),
            LineKind::Deletion => ('-', RED),
            _ => (' ', DIM),
        };
        if cfg.use_color {
            let _ = writeln!(out, "{color}{sigil}{content}{RESET}");
        } else {
            let _ = writeln!(out, "{sigil}{content}");
        }
        i += 1;
    }
}

fn render_line(
    out: &mut String,
    line: &DiffLine,
    opts: &FormatOptions,
    cfg: &RenderConfig,
    num_width: usize,
    omit_plus_prefix: bool,
) {
    let is_ai = opts.preset == OutputPreset::Ai;
    let is_human = opts.preset == OutputPreset::Human;

    if line.kind == LineKind::NoNewline {
        if opts.show_no_newline {
            write_colored_line(out, &line.content, DIM, cfg.use_color);
        }
        return;
    }

    if let LineKind::DefRef(id) = line.kind {
        let s = format!("${id}");
        write_colored_line(out, &s, YELLOW, cfg.use_color);
        return;
    }

    if is_ai && line.content.trim().is_empty() {
        return;
    }

    let content: Cow<'_, str> = if is_ai {
        compress_ai_line(&line.content)
    } else {
        Cow::Borrowed(&line.content)
    };

    if line.kind == LineKind::Combined {
        write_colored_line(out, &content, DIM, cfg.use_color);
        return;
    }

    let (sigil, color) = match line.kind {
        LineKind::Addition => ('+', GREEN),
        LineKind::Deletion => ('-', RED),
        _ => (' ', DIM),
    };

    if opts.show_line_numbers {
        let gutter = if is_human {
            format!(
                "  {sigil} {:>width$} | ",
                line.line_number,
                width = num_width
            )
        } else {
            format!("{sigil}{:>width$}|", line.line_number, width = num_width)
        };
        if cfg.use_color {
            let _ = writeln!(out, "{color}{gutter}{content}{RESET}");
        } else {
            let _ = writeln!(out, "{gutter}{content}");
        }
        return;
    }

    if omit_plus_prefix && line.kind == LineKind::Addition {
        write_colored_line(out, &content, color, cfg.use_color);
    } else if cfg.use_color {
        let _ = writeln!(out, "{color}{sigil}{content}{RESET}");
    } else {
        let _ = writeln!(out, "{sigil}{content}");
    }
}

fn compress_ai_line(raw: &str) -> Cow<'_, str> {
    let trimmed_end = raw.trim_end();
    let leading_spaces = trimmed_end.bytes().take_while(|&b| b == b' ').count();

    let rest = &trimmed_end[leading_spaces..];
    let (tabs, rem) = if leading_spaces < 2 {
        (0, leading_spaces)
    } else if leading_spaces % 4 == 0 {
        (leading_spaces / 4, 0)
    } else if leading_spaces % 2 == 0 {
        (leading_spaces / 2, 0)
    } else {
        (leading_spaces / 4, leading_spaces % 4)
    };

    let has_double_space = rest.contains("  ");
    if tabs == 0 && !has_double_space && leading_spaces == rem {
        return Cow::Borrowed(trimmed_end);
    }

    let mut buf = String::with_capacity(tabs + rem + rest.len());
    for _ in 0..tabs {
        buf.push('\t');
    }
    for _ in 0..rem {
        buf.push(' ');
    }

    let mut prev_space = false;
    for ch in rest.chars() {
        if ch == ' ' {
            if !prev_space {
                buf.push(' ');
            }
            prev_space = true;
        } else {
            buf.push(ch);
            prev_space = false;
        }
    }

    Cow::Owned(buf)
}

fn format_file_path(file: &FileDiff, root: Option<&str>) -> String {
    match file.status {
        FileStatus::Renamed(_) | FileStatus::Copied(_) if file.old_path != file.new_path => {
            format!(
                "{} -> {}",
                strip_root(&file.old_path, root),
                strip_root(&file.new_path, root)
            )
        }
        FileStatus::Deleted => strip_root(&file.old_path, root).to_string(),
        _ => strip_root(&file.new_path, root).to_string(),
    }
}

fn strip_root<'a>(path: &'a str, root: Option<&str>) -> &'a str {
    match root {
        Some(prefix) => path.strip_prefix(prefix).unwrap_or(path),
        None => path,
    }
}

fn write_colored_line(out: &mut String, line: &str, color: &str, use_color: bool) {
    if use_color {
        let _ = writeln!(out, "{color}{line}{RESET}");
    } else {
        let _ = writeln!(out, "{line}");
    }
}
