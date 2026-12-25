use crate::error::AppError;
use crate::filter::{FileFilter, MINIFIED_FILE_BYTES, MINIFIED_LINE_LEN};
use crate::model::{
    CommitMeta, CommitSection, DiffDocument, DiffLine, FileDiff, FileStatus, Hunk, LineKind,
    SkippedEntry,
};
use std::fs;

const META_PREFIX: &str = "BETTER_GIT_DIFF_META:";
const BINARY_SNIFF_LEN: usize = 8000;

pub fn parse_diff(
    raw: &str,
    untracked_paths: &[String],
    filter: &FileFilter<'_>,
) -> Result<DiffDocument, AppError> {
    let mut doc = DiffDocument::default();
    let mut current_commit = CommitSection::default();
    let mut active_file: Option<FileBuilder> = None;

    for raw_line in raw.lines() {
        let no_cr = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let stripped = strip_ansi(no_cr);
        let line = stripped.as_str();

        if let Some(payload) = line.strip_prefix(META_PREFIX) {
            flush_file(&mut active_file, &mut current_commit, filter);
            if current_commit.meta.is_some() || !current_commit.is_empty() {
                doc.commits.push(current_commit);
            }
            current_commit = CommitSection {
                meta: parse_meta_line(payload),
                ..CommitSection::default()
            };
            continue;
        }

        if line.starts_with("diff --git ") {
            flush_file(&mut active_file, &mut current_commit, filter);
            let (old_guess, new_guess) = parse_diff_git_paths(line);
            active_file = Some(FileBuilder::new(old_guess, new_guess, line));
            continue;
        }

        if let Some(builder) = active_file.as_mut() {
            builder.feed_line(line);
        }
    }

    flush_file(&mut active_file, &mut current_commit, filter);

    for path in untracked_paths {
        append_untracked_file(path, filter, &mut current_commit)?;
    }

    if current_commit.meta.is_some() || !current_commit.is_empty() {
        doc.commits.push(current_commit);
    }

    Ok(doc)
}

fn append_untracked_file(
    path: &str,
    filter: &FileFilter<'_>,
    commit: &mut CommitSection,
) -> Result<(), AppError> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(_) => return Ok(()),
    };

    let size_bytes = bytes.len();
    let sniff_end = bytes.len().min(BINARY_SNIFF_LEN);
    let is_binary = bytes[..sniff_end].contains(&0);

    if is_binary {
        if let Some(reason) = filter.classify(path, true, false) {
            commit.skipped_files.push(SkippedEntry {
                path: path.to_string(),
                reason,
                additions: 0,
                deletions: 0,
                size_bytes: Some(size_bytes),
            });
        } else {
            commit.files.push(FileDiff {
                old_path: "/dev/null".to_string(),
                new_path: path.to_string(),
                status: FileStatus::Binary,
                old_mode: None,
                new_mode: Some("100644".to_string()),
                raw_headers: vec![
                    format!("diff --git a/{path} b/{path}"),
                    "new file mode 100644".to_string(),
                    format!("Binary files /dev/null and b/{path} differ"),
                ],
                hunks: Vec::new(),
                additions: 0,
                deletions: 0,
                size_bytes: Some(size_bytes),
            });
        }
        return Ok(());
    }

    let text = String::from_utf8_lossy(&bytes);
    let mut lines = Vec::new();
    let mut has_long_line = false;
    for (idx, raw_line) in text.lines().enumerate() {
        let content = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if content.len() > MINIFIED_LINE_LEN {
            has_long_line = true;
        }
        lines.push(DiffLine {
            kind: LineKind::Addition,
            line_number: idx + 1,
            content: content.to_string(),
        });
    }

    let count = lines.len();
    let is_minified = size_bytes > MINIFIED_FILE_BYTES && has_long_line;

    if let Some(reason) = filter.classify(path, false, is_minified) {
        commit.skipped_files.push(SkippedEntry {
            path: path.to_string(),
            reason,
            additions: count,
            deletions: 0,
            size_bytes: Some(size_bytes),
        });
        return Ok(());
    }

    let hunks = if count == 0 {
        Vec::new()
    } else {
        vec![Hunk {
            header: format!("@@ -0,0 +1,{count} @@"),
            scope: None,
            old_start: 0,
            new_start: 1,
            is_combined: false,
            lines,
        }]
    };

    commit.files.push(FileDiff {
        old_path: "/dev/null".to_string(),
        new_path: path.to_string(),
        status: FileStatus::Added,
        old_mode: None,
        new_mode: Some("100644".to_string()),
        raw_headers: vec![
            format!("diff --git a/{path} b/{path}"),
            "new file mode 100644".to_string(),
            "--- /dev/null".to_string(),
            format!("+++ b/{path}"),
        ],
        hunks,
        additions: count,
        deletions: 0,
        size_bytes: Some(size_bytes),
    });

    Ok(())
}

fn flush_file(
    active_file: &mut Option<FileBuilder>,
    commit: &mut CommitSection,
    filter: &FileFilter<'_>,
) {
    let Some(builder) = active_file.take() else {
        return;
    };

    let file = builder.build();
    let is_binary = file.status == FileStatus::Binary;
    let is_minified = file
        .hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .any(|l| l.kind != LineKind::NoNewline && l.content.len() > MINIFIED_LINE_LEN)
        && file.additions.saturating_add(file.deletions) > 0;
    let check_path = file.primary_path().to_string();

    if let Some(reason) = filter.classify(&check_path, is_binary, is_minified) {
        commit.skipped_files.push(SkippedEntry {
            path: check_path,
            reason,
            additions: file.additions,
            deletions: file.deletions,
            size_bytes: file.size_bytes,
        });
    } else {
        commit.files.push(file);
    }
}

fn parse_meta_line(payload: &str) -> Option<CommitMeta> {
    let mut parts = payload.splitn(4, '\0');
    Some(CommitMeta {
        hash: parts.next()?.to_string(),
        author: parts.next().unwrap_or_default().to_string(),
        date: parts.next().unwrap_or_default().to_string(),
        message: parts.next().unwrap_or_default().to_string(),
    })
}

fn strip_ansi(input: &str) -> String {
    if !input.as_bytes().contains(&0x1b) {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn unquote_git_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if !(trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2) {
        return trimmed.to_string();
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut bytes = Vec::with_capacity(inner.len());
    let mut iter = inner.bytes().peekable();

    while let Some(b) = iter.next() {
        if b == b'\\' {
            match iter.next() {
                Some(b'\\') => bytes.push(b'\\'),
                Some(b'"') => bytes.push(b'"'),
                Some(b'n') => bytes.push(b'\n'),
                Some(b'r') => bytes.push(b'\r'),
                Some(b't') => bytes.push(b'\t'),
                Some(d1 @ b'0'..=b'7') => {
                    let mut val = d1 - b'0';
                    for _ in 0..2 {
                        if let Some(&d @ b'0'..=b'7') = iter.peek() {
                            val = val.wrapping_mul(8).wrapping_add(d - b'0');
                            iter.next();
                        } else {
                            break;
                        }
                    }
                    bytes.push(val);
                }
                Some(other) => {
                    bytes.push(b'\\');
                    bytes.push(other);
                }
                None => bytes.push(b'\\'),
            }
        } else {
            bytes.push(b);
        }
    }

    String::from_utf8_lossy(&bytes).into_owned()
}

fn strip_diff_prefix(raw: &str) -> String {
    let unquoted = unquote_git_path(raw);
    for prefix in ["a/", "b/", "i/", "w/", "c/", "o/"] {
        if let Some(rest) = unquoted.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    unquoted
}

fn parse_diff_git_paths(line: &str) -> (String, String) {
    let rest = line.strip_prefix("diff --git ").unwrap_or("");
    if rest.len() > 2 && rest.len() % 2 == 1 {
        let mid = rest.len() / 2;
        if rest.as_bytes().get(mid) == Some(&b' ') {
            let (left, right_with_space) = rest.split_at(mid);
            let right = &right_with_space[1..];
            let a = strip_diff_prefix(left);
            let b = strip_diff_prefix(right);
            if a == b {
                return (a, b);
            }
        }
    }
    if let Some((a_part, b_part)) = rest.split_once(" b/") {
        return (strip_diff_prefix(a_part), unquote_git_path(b_part));
    }
    if let Some((a_part, b_part)) = rest.split_once(" w/") {
        return (strip_diff_prefix(a_part), unquote_git_path(b_part));
    }
    let single = strip_diff_prefix(rest);
    (single.clone(), single)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawStatusKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Binary,
}

struct FileBuilder {
    old_path: String,
    new_path: String,
    old_mode: Option<String>,
    new_mode: Option<String>,
    status_kind: RawStatusKind,
    similarity: Option<u8>,
    raw_headers: Vec<String>,
    hunks: Vec<Hunk>,
    current_hunk: Option<Hunk>,
    old_line: usize,
    new_line: usize,
    additions: usize,
    deletions: usize,
    in_hunks: bool,
}

impl FileBuilder {
    fn new(old_path: String, new_path: String, first_header: &str) -> Self {
        Self {
            old_path,
            new_path,
            old_mode: None,
            new_mode: None,
            status_kind: RawStatusKind::Modified,
            similarity: None,
            raw_headers: vec![first_header.to_string()],
            hunks: Vec::new(),
            current_hunk: None,
            old_line: 0,
            new_line: 0,
            additions: 0,
            deletions: 0,
            in_hunks: false,
        }
    }

    fn feed_line(&mut self, line: &str) {
        if line.starts_with("@@ ") || line.starts_with("@@@ ") {
            if let Some(hunk) = self.current_hunk.take() {
                self.hunks.push(hunk);
            }
            self.in_hunks = true;
            let is_combined = line.starts_with("@@@ ");
            let (old_start, new_start, scope) = parse_hunk_header(line, is_combined);
            self.old_line = old_start;
            self.new_line = new_start;
            self.current_hunk = Some(Hunk {
                header: line.to_string(),
                scope,
                old_start,
                new_start,
                is_combined,
                lines: Vec::new(),
            });
            return;
        }

        if !self.in_hunks {
            self.raw_headers.push(line.to_string());
            self.parse_extended_header(line);
            return;
        }

        if let Some(hunk) = self.current_hunk.as_mut() {
            if hunk.is_combined {
                if line.starts_with('\\') {
                    hunk.lines.push(DiffLine {
                        kind: LineKind::NoNewline,
                        line_number: 0,
                        content: line.to_string(),
                    });
                } else {
                    if line.starts_with("++") || line.starts_with("+ ") || line.starts_with(" +") {
                        self.additions += 1;
                    } else if line.starts_with("--")
                        || line.starts_with("- ")
                        || line.starts_with(" -")
                    {
                        self.deletions += 1;
                    }
                    hunk.lines.push(DiffLine {
                        kind: LineKind::Combined,
                        line_number: self.new_line,
                        content: line.to_string(),
                    });
                    self.new_line += 1;
                }
                return;
            }

            if let Some(content) = line.strip_prefix('+') {
                self.additions += 1;
                hunk.lines.push(DiffLine {
                    kind: LineKind::Addition,
                    line_number: self.new_line,
                    content: content.to_string(),
                });
                self.new_line += 1;
            } else if let Some(content) = line.strip_prefix('-') {
                self.deletions += 1;
                hunk.lines.push(DiffLine {
                    kind: LineKind::Deletion,
                    line_number: self.old_line,
                    content: content.to_string(),
                });
                self.old_line += 1;
            } else if let Some(content) = line.strip_prefix(' ') {
                hunk.lines.push(DiffLine {
                    kind: LineKind::Context,
                    line_number: self.new_line,
                    content: content.to_string(),
                });
                self.old_line += 1;
                self.new_line += 1;
            } else if line.starts_with('\\') {
                hunk.lines.push(DiffLine {
                    kind: LineKind::NoNewline,
                    line_number: 0,
                    content: line.to_string(),
                });
            }
        }
    }

    fn parse_extended_header(&mut self, line: &str) {
        if let Some(mode) = line.strip_prefix("new file mode ") {
            self.status_kind = RawStatusKind::Added;
            self.new_mode = Some(mode.trim().to_string());
        } else if let Some(mode) = line.strip_prefix("deleted file mode ") {
            self.status_kind = RawStatusKind::Deleted;
            self.old_mode = Some(mode.trim().to_string());
        } else if let Some(mode) = line.strip_prefix("old mode ") {
            self.old_mode = Some(mode.trim().to_string());
            if self.status_kind == RawStatusKind::Modified {
                self.status_kind = RawStatusKind::TypeChanged;
            }
        } else if let Some(mode) = line.strip_prefix("new mode ") {
            self.new_mode = Some(mode.trim().to_string());
            if self.status_kind == RawStatusKind::Modified {
                self.status_kind = RawStatusKind::TypeChanged;
            }
        } else if let Some(pct_str) = line.strip_prefix("similarity index ") {
            self.similarity = pct_str.trim().trim_end_matches('%').parse::<u8>().ok();
        } else if let Some(from) = line.strip_prefix("rename from ") {
            self.old_path = unquote_git_path(from);
            self.status_kind = RawStatusKind::Renamed;
        } else if let Some(to) = line.strip_prefix("rename to ") {
            self.new_path = unquote_git_path(to);
            self.status_kind = RawStatusKind::Renamed;
        } else if let Some(from) = line.strip_prefix("copy from ") {
            self.old_path = unquote_git_path(from);
            self.status_kind = RawStatusKind::Copied;
        } else if let Some(to) = line.strip_prefix("copy to ") {
            self.new_path = unquote_git_path(to);
            self.status_kind = RawStatusKind::Copied;
        } else if let Some(old_p) = line.strip_prefix("--- ") {
            if old_p.trim() == "/dev/null" {
                self.status_kind = RawStatusKind::Added;
                self.old_path = "/dev/null".to_string();
            } else {
                self.old_path = strip_diff_prefix(old_p);
            }
        } else if let Some(new_p) = line.strip_prefix("+++ ") {
            if new_p.trim() == "/dev/null" {
                self.status_kind = RawStatusKind::Deleted;
                self.new_path = "/dev/null".to_string();
            } else {
                self.new_path = strip_diff_prefix(new_p);
            }
        } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
            self.status_kind = RawStatusKind::Binary;
        }
    }

    fn build(mut self) -> FileDiff {
        if let Some(hunk) = self.current_hunk.take() {
            self.hunks.push(hunk);
        }
        let status = match self.status_kind {
            RawStatusKind::Modified => FileStatus::Modified,
            RawStatusKind::Added => FileStatus::Added,
            RawStatusKind::Deleted => FileStatus::Deleted,
            RawStatusKind::Renamed => FileStatus::Renamed(self.similarity),
            RawStatusKind::Copied => FileStatus::Copied(self.similarity),
            RawStatusKind::TypeChanged => FileStatus::TypeChanged,
            RawStatusKind::Binary => FileStatus::Binary,
        };
        FileDiff {
            old_path: self.old_path,
            new_path: self.new_path,
            status,
            old_mode: self.old_mode,
            new_mode: self.new_mode,
            raw_headers: self.raw_headers,
            hunks: self.hunks,
            additions: self.additions,
            deletions: self.deletions,
            size_bytes: None,
        }
    }
}

fn parse_hunk_header(header: &str, is_combined: bool) -> (usize, usize, Option<String>) {
    let opener = if is_combined { "@@@ " } else { "@@ " };
    let closer = if is_combined { " @@@" } else { " @@" };

    let (range, scope_raw) = header
        .strip_prefix(opener)
        .and_then(|s| s.split_once(closer))
        .unwrap_or(("", ""));

    let mut old_start = 1;
    let mut new_start = 1;

    for token in range.split_whitespace() {
        if let Some(old_part) = token.strip_prefix('-') {
            let num = old_part.split(',').next().unwrap_or("1");
            old_start = num.parse().unwrap_or(1);
        } else if let Some(new_part) = token.strip_prefix('+') {
            let num = new_part.split(',').next().unwrap_or("1");
            new_start = num.parse().unwrap_or(1);
        }
    }

    let scope = {
        let s = scope_raw.trim();
        if s.is_empty() {
            None
        } else {
            Some(s.to_string())
        }
    };

    (old_start, new_start, scope)
}
