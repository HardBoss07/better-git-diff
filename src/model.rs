#[derive(Debug, Default)]
pub struct DiffDocument {
    pub commits: Vec<CommitSection>,
}

impl DiffDocument {
    pub fn is_empty(&self) -> bool {
        self.commits
            .iter()
            .all(|c| c.meta.is_none() && c.is_empty())
    }
}

#[derive(Debug, Default)]
pub struct CommitSection {
    pub meta: Option<CommitMeta>,
    pub root_prefix: Option<String>,
    pub defs: Vec<HoistedDef>,
    pub dir_moves: Vec<DirMove>,
    pub dir_deletes: Vec<DirDelete>,
    pub files: Vec<FileDiff>,
    pub deleted_files: Vec<DeletedEntry>,
    pub skipped_files: Vec<SkippedEntry>,
}

impl CommitSection {
    pub fn is_empty(&self) -> bool {
        self.dir_moves.is_empty()
            && self.dir_deletes.is_empty()
            && self.files.is_empty()
            && self.deleted_files.is_empty()
            && self.skipped_files.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct CommitMeta {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct HoistedDef {
    pub id: usize,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone)]
pub struct DirMove {
    pub old_dir: String,
    pub new_dir: String,
    pub file_count: usize,
}

#[derive(Debug, Clone)]
pub struct DirDelete {
    pub dir: String,
    pub file_count: usize,
    pub total_lines: usize,
}

#[derive(Debug, Clone)]
pub struct DeletedEntry {
    pub path: String,
    pub lines: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Generated,
    Lockfile,
    Binary,
    Minified,
    Excluded,
}

impl SkipReason {
    pub fn label(self) -> &'static str {
        match self {
            SkipReason::Generated => "gen",
            SkipReason::Lockfile => "lock",
            SkipReason::Binary => "bin",
            SkipReason::Minified => "min",
            SkipReason::Excluded => "excl",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SkippedEntry {
    pub path: String,
    pub reason: SkipReason,
    pub additions: usize,
    pub deletions: usize,
    pub size_bytes: Option<usize>,
}

impl SkippedEntry {
    pub fn total_changes(&self) -> usize {
        self.additions.saturating_add(self.deletions)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EolChange {
    Mixed,
}

impl EolChange {
    pub fn label(self) -> &'static str {
        match self {
            EolChange::Mixed => "mixed-eol",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStatus {
    Modified,
    Added,
    Deleted,
    Renamed(Option<u8>),
    Copied(Option<u8>),
    TypeChanged,
    Binary,
    FormatOnly,
    EolOnly(EolChange),
}

impl FileStatus {
    pub fn badge(&self) -> String {
        match self {
            FileStatus::Modified => "M".to_string(),
            FileStatus::Added => "A".to_string(),
            FileStatus::Deleted => "D".to_string(),
            FileStatus::Renamed(Some(pct)) => format!("R {pct}%"),
            FileStatus::Renamed(None) => "R".to_string(),
            FileStatus::Copied(Some(pct)) => format!("C {pct}%"),
            FileStatus::Copied(None) => "C".to_string(),
            FileStatus::TypeChanged => "T".to_string(),
            FileStatus::Binary => "B".to_string(),
            FileStatus::FormatOnly => "FMT".to_string(),
            FileStatus::EolOnly(_) => "EOL".to_string(),
        }
    }

    pub fn ai_badge(&self) -> String {
        match self {
            FileStatus::Modified => "M".to_string(),
            FileStatus::Added => "A".to_string(),
            FileStatus::Deleted => "D".to_string(),
            FileStatus::Renamed(Some(100)) => "MV".to_string(),
            FileStatus::Renamed(Some(pct)) => format!("R{pct}"),
            FileStatus::Renamed(None) => "R".to_string(),
            FileStatus::Copied(Some(100)) => "CP".to_string(),
            FileStatus::Copied(Some(pct)) => format!("C{pct}"),
            FileStatus::Copied(None) => "C".to_string(),
            FileStatus::TypeChanged => "T".to_string(),
            FileStatus::Binary => "BIN".to_string(),
            FileStatus::FormatOnly => "FMT".to_string(),
            FileStatus::EolOnly(_) => "EOL".to_string(),
        }
    }
}

#[derive(Debug)]
pub struct FileDiff {
    pub old_path: String,
    pub new_path: String,
    pub status: FileStatus,
    pub old_mode: Option<String>,
    pub new_mode: Option<String>,
    pub raw_headers: Vec<String>,
    pub hunks: Vec<Hunk>,
    pub additions: usize,
    pub deletions: usize,
    pub size_bytes: Option<usize>,
}

impl FileDiff {
    pub fn primary_path(&self) -> &str {
        if self.status == FileStatus::Deleted || self.new_path == "/dev/null" {
            &self.old_path
        } else {
            &self.new_path
        }
    }

    pub fn is_mode_only(&self) -> bool {
        self.hunks.is_empty()
            && self.old_mode.is_some()
            && self.new_mode.is_some()
            && self.old_mode != self.new_mode
    }

    pub fn mode_summary(&self) -> Option<String> {
        let (old, new) = (self.old_mode.as_deref()?, self.new_mode.as_deref()?);
        if old == new {
            return None;
        }
        if old == "100644" && new == "100755" {
            Some("+x".to_string())
        } else if old == "100755" && new == "100644" {
            Some("-x".to_string())
        } else {
            Some(format!("{old} -> {new}"))
        }
    }

    pub fn max_line_number(&self) -> usize {
        self.hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .filter(|l| l.kind != LineKind::NoNewline && l.kind != LineKind::Combined)
            .map(|l| l.line_number)
            .max()
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone)]
pub struct Hunk {
    pub header: String,
    pub scope: Option<String>,
    pub old_start: usize,
    pub new_start: usize,
    pub is_combined: bool,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Addition,
    Deletion,
    Context,
    NoNewline,
    Combined,
    DefRef(usize),
}

#[derive(Debug, Clone)]
pub struct DiffLine {
    pub kind: LineKind,
    pub line_number: usize,
    pub content: String,
}
