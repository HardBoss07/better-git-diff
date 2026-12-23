use crate::cli::{FormatOptions, OutputPreset};
use crate::model::{CommitMeta, DiffDocument, DiffLine, FileDiff, FileStatus, LineKind};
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
    let mut first_block = true;
    let is_ai = opts.preset == OutputPreset::Ai;

    for commit in &doc.commits {
        if let Some(meta) = &commit.meta {
            if let Some(header) = format_commit_meta(meta, opts, cfg) {
                if !first_block && !is_ai {
                    out.push('\n');
                }
                first_block = false;
                out.push_str(&header);
                out.push('\n');
            }
        }

        for file in &commit.files {
            if !first_block && !is_ai {
                out.push('\n');
            }
            first_block = false;
            render_file(&mut out, file, opts, cfg);
        }
    }

    if !doc.deleted_files.is_empty() {
        if !first_block && !is_ai {
            out.push('\n');
        }
        first_block = false;
        let msg = format_deleted(&doc.deleted_files, opts.preset);
        if cfg.use_color {
            let _ = writeln!(out, "{RED}{msg}{RESET}");
        } else {
            let _ = writeln!(out, "{msg}");
        }
    }

    if !doc.skipped_files.is_empty() {
        if !first_block && !is_ai {
            out.push('\n');
        }
        let msg = format_skipped(&doc.skipped_files, opts.preset);
        if cfg.use_color {
            let _ = writeln!(out, "{DIM}{msg}{RESET}");
        } else {
            let _ = writeln!(out, "{msg}");
        }
    }

    out
}

fn format_deleted(deleted: &[String], preset: OutputPreset) -> String {
    match preset {
        OutputPreset::Ai => deleted
            .iter()
            .map(|p| format!("[D] {p}"))
            .collect::<Vec<_>>()
            .join("\n"),
        OutputPreset::Human => {
            let count = deleted.len();
            let noun = if count == 1 { "file" } else { "files" };
            format!(
                "Deleted {count} {noun}: {} (use -d or --deleted to include deleted files)",
                deleted.join(", ")
            )
        }
        OutputPreset::Default => format!(
            "deleted: {} (use -d or --deleted to include deleted files)",
            deleted.join(", ")
        ),
    }
}

fn format_skipped(skipped: &[String], preset: OutputPreset) -> String {
    match preset {
        OutputPreset::Human => {
            let count = skipped.len();
            let noun = if count == 1 { "file" } else { "files" };
            format!(
                "Skipped {count} generated {noun}: {} (use --all-files to include)",
                skipped.join(", ")
            )
        }
        OutputPreset::Default => format!("skipped: {}", skipped.join(", ")),
        OutputPreset::Ai => format!("skip:{}", skipped.join(",")),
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

fn render_file(out: &mut String, file: &FileDiff, opts: &FormatOptions, cfg: &RenderConfig) {
    let is_human = opts.preset == OutputPreset::Human;
    let is_ai = opts.preset == OutputPreset::Ai;

    let title = if is_human {
        format!("{}   [{}]", file.display_path(), file.status.badge())
    } else if is_ai {
        if file.status == FileStatus::Modified {
            file.display_path()
        } else {
            format!("{}[{}]", file.display_path(), file.status.badge())
        }
    } else {
        format!("{} [{}]", file.display_path(), file.status.badge())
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
            if cfg.use_color {
                let _ = writeln!(out, "{DIM}{h}{RESET}");
            } else {
                let _ = writeln!(out, "{h}");
            }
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
            if cfg.use_color {
                let _ = writeln!(out, "{CYAN}{}{RESET}", hunk.header);
            } else {
                let _ = writeln!(out, "{}", hunk.header);
            }
        } else if is_human {
            if idx > 0 {
                if cfg.use_color {
                    let _ = writeln!(out, "  {DIM}---{RESET}");
                } else {
                    let _ = writeln!(out, "  ---");
                }
            }
        } else if file.status != FileStatus::Added && !(is_ai && single_hunk_at_start) {
            let anchor = if hunk.old_start == hunk.new_start {
                format!("@{}", hunk.new_start)
            } else {
                format!("@{},{}", hunk.old_start, hunk.new_start)
            };
            if cfg.use_color {
                let _ = writeln!(out, "{CYAN}{anchor}{RESET}");
            } else {
                let _ = writeln!(out, "{anchor}");
            }
        }

        if is_ai && !opts.show_line_numbers && !omit_plus_prefix {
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
        if curr.content.trim().is_empty() {
            i += 1;
            continue;
        }

        // Pair adjacent deletion + addition when inline delta is shorter
        if curr.kind == LineKind::Deletion && i + 1 < lines.len() {
            let next = &lines[i + 1];
            if next.kind == LineKind::Addition && !next.content.trim().is_empty() {
                let old_c = compress_ai_line(&curr.content);
                let new_c = compress_ai_line(&next.content);
                if let Some(inline) = try_inline_replace(&old_c, &new_c) {
                    if cfg.use_color {
                        let _ = writeln!(out, "{YELLOW}~{inline}{RESET}");
                    } else {
                        let _ = writeln!(out, "~{inline}");
                    }
                    i += 2;
                    continue;
                }
            }
        }

        let content = compress_ai_line(&curr.content);
        let (sigil, color) = match curr.kind {
            LineKind::Addition => ('+', GREEN),
            LineKind::Deletion => ('-', RED),
            LineKind::Context | LineKind::NoNewline => (' ', DIM),
        };
        if cfg.use_color {
            let _ = writeln!(out, "{color}{sigil}{content}{RESET}");
        } else {
            let _ = writeln!(out, "{sigil}{content}");
        }
        i += 1;
    }
}

fn try_inline_replace(old: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }

    let old_bytes = old.as_bytes();
    let new_bytes = new.as_bytes();
    let max_prefix = old_bytes.len().min(new_bytes.len());

    let mut prefix = 0;
    while prefix < max_prefix && old_bytes[prefix] == new_bytes[prefix] {
        prefix += 1;
    }
    // Snap prefix back to a valid UTF-8 char boundary
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }

    let old_rest = &old_bytes[prefix..];
    let new_rest = &new_bytes[prefix..];
    let max_suffix = old_rest.len().min(new_rest.len());

    let mut suffix = 0;
    while suffix < max_suffix
        && old_rest[old_rest.len() - 1 - suffix] == new_rest[new_rest.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix))
    {
        suffix -= 1;
    }

    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];
    let head = &old[..prefix];
    let tail = &old[old.len() - suffix..];

    let candidate = format!("{head}{{{old_mid}=>{new_mid}}}{tail}");
    // Only use inline replacement if it is meaningfully shorter than emitting both lines
    if candidate.len() + 3 < old.len() + new.len() {
        Some(candidate)
    } else {
        None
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
            if cfg.use_color {
                let _ = writeln!(out, "{DIM}{}{RESET}", line.content);
            } else {
                let _ = writeln!(out, "{}", line.content);
            }
        }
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

    let (sigil, color) = match line.kind {
        LineKind::Addition => ('+', GREEN),
        LineKind::Deletion => ('-', RED),
        LineKind::Context | LineKind::NoNewline => (' ', DIM),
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
        if cfg.use_color {
            let _ = writeln!(out, "{color}{content}{RESET}");
        } else {
            let _ = writeln!(out, "{content}");
        }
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
