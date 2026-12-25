use crate::cli::{FormatOptions, OutputPreset};
use crate::filter::FileFilter;
use crate::model::{
    CommitSection, DeletedEntry, DiffDocument, DiffLine, EolChange, FileDiff, FileStatus,
    HoistedDef, Hunk, LineKind,
};
use crate::rename::{collapse_dir_deletes, detect_renames_and_collapse};
use std::collections::HashMap;

const MIN_DEF_HITS: usize = 3;

pub fn optimize_document(doc: &mut DiffDocument, filter: &FileFilter<'_>, format: &FormatOptions) {
    if format.raw {
        return;
    }

    let rename_ctx = format.trim_context.unwrap_or(0);
    let is_ai = format.preset == OutputPreset::Ai;

    for commit in &mut doc.commits {
        if let Some(ctx) = format.trim_context {
            for file in &mut commit.files {
                trim_file_context(file, ctx);
            }
        }

        detect_renames_and_collapse(commit, rename_ctx);

        for file in &mut commit.files {
            collapse_format_or_eol(file);
        }

        omit_deleted_files(commit, filter);
        collapse_dir_deletes(commit);

        if is_ai && !format.show_line_numbers {
            hoist_repeated_edits(commit);
        }

        if is_ai {
            commit.root_prefix = compute_root_prefix(commit);
        }
    }
}

fn trim_file_context(file: &mut FileDiff, max_ctx: usize) {
    if file.status == FileStatus::Added {
        return;
    }

    for hunk in &mut file.hunks {
        if hunk.is_combined {
            continue;
        }
        let changed: Vec<usize> = hunk
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| matches!(l.kind, LineKind::Addition | LineKind::Deletion))
            .map(|(i, _)| i)
            .collect();

        if changed.is_empty() {
            continue;
        }

        let mut keep = vec![false; hunk.lines.len()];
        for &ci in &changed {
            let start = ci.saturating_sub(max_ctx);
            let end = (ci + max_ctx + 1).min(hunk.lines.len());
            for flag in &mut keep[start..end] {
                *flag = true;
            }
        }

        let mut kept_lines = Vec::with_capacity(hunk.lines.len());
        let mut first_new = None;
        for (i, line) in hunk.lines.drain(..).enumerate() {
            if keep[i] || line.kind == LineKind::NoNewline {
                if first_new.is_none() && line.kind != LineKind::NoNewline {
                    first_new = Some(line.line_number);
                }
                kept_lines.push(line);
            }
        }

        if let Some(first) = first_new {
            hunk.new_start = first;
            if hunk.old_start == 0 {
                hunk.old_start = first;
            }
        }
        hunk.lines = kept_lines;
    }
}

fn collapse_format_or_eol(file: &mut FileDiff) {
    if file.status != FileStatus::Modified || file.hunks.is_empty() {
        return;
    }

    let mut old_lines = Vec::new();
    let mut new_lines = Vec::new();

    for hunk in &file.hunks {
        if hunk.is_combined {
            return;
        }
        for line in &hunk.lines {
            match line.kind {
                LineKind::Deletion => old_lines.push(line.content.as_str()),
                LineKind::Addition => new_lines.push(line.content.as_str()),
                _ => {}
            }
        }
    }

    if old_lines.is_empty() || new_lines.is_empty() {
        return;
    }

    if old_lines.len() == new_lines.len()
        && old_lines
            .iter()
            .zip(new_lines.iter())
            .all(|(o, n)| o.strip_suffix('\r').unwrap_or(o) == n.strip_suffix('\r').unwrap_or(n))
    {
        file.status = FileStatus::EolOnly(EolChange::Mixed);
        file.hunks.clear();
        file.additions = 0;
        file.deletions = 0;
        return;
    }

    let old_nows: String = old_lines
        .iter()
        .flat_map(|s| s.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let new_nows: String = new_lines
        .iter()
        .flat_map(|s| s.chars())
        .filter(|c| !c.is_whitespace())
        .collect();

    if !old_nows.is_empty() && old_nows == new_nows {
        file.status = FileStatus::FormatOnly;
        file.hunks.clear();
        file.additions = 0;
        file.deletions = 0;
    }
}

fn omit_deleted_files(commit: &mut CommitSection, filter: &FileFilter<'_>) {
    let mut keep = Vec::with_capacity(commit.files.len());
    for file in commit.files.drain(..) {
        if file.status == FileStatus::Deleted && filter.should_omit_deleted(&file.old_path) {
            commit.deleted_files.push(DeletedEntry {
                path: file.old_path,
                lines: file.deletions,
            });
        } else {
            keep.push(file);
        }
    }
    commit.files = keep;
}

fn hoist_repeated_edits(commit: &mut CommitSection) {
    let mut counts: HashMap<(String, String), usize> = HashMap::new();

    for file in &commit.files {
        if file.status == FileStatus::Added {
            continue;
        }
        for hunk in &file.hunks {
            if hunk.is_combined {
                continue;
            }
            for_each_adjacent_pair(&hunk.lines, |old_s, new_s| {
                let o = old_s.trim().to_string();
                let n = new_s.trim().to_string();
                if !o.is_empty() && !n.is_empty() && o != n {
                    *counts.entry((o, n)).or_insert(0) += 1;
                }
            });
        }
    }

    let mut candidates: Vec<((String, String), usize)> = counts
        .into_iter()
        .filter(|((o, n), hits)| {
            *hits >= MIN_DEF_HITS && (o.len() + n.len() + 4) * (*hits - 1) > 12
        })
        .collect();

    if candidates.is_empty() {
        return;
    }

    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut id_map: HashMap<(String, String), usize> = HashMap::new();
    for (idx, ((old, new), _hits)) in candidates.into_iter().enumerate() {
        let id = idx + 1;
        id_map.insert((old.clone(), new.clone()), id);
        commit.defs.push(HoistedDef { id, old, new });
    }

    for file in &mut commit.files {
        if file.status == FileStatus::Added {
            continue;
        }
        for hunk in &mut file.hunks {
            replace_pairs_with_defs(hunk, &id_map);
        }
    }
}

fn for_each_adjacent_pair(lines: &[DiffLine], mut f: impl FnMut(&str, &str)) {
    let mut i = 0;
    while i + 1 < lines.len() {
        if lines[i].kind == LineKind::Deletion && lines[i + 1].kind == LineKind::Addition {
            f(&lines[i].content, &lines[i + 1].content);
            i += 2;
        } else {
            i += 1;
        }
    }
}

fn replace_pairs_with_defs(hunk: &mut Hunk, id_map: &HashMap<(String, String), usize>) {
    let mut out = Vec::with_capacity(hunk.lines.len());
    let mut i = 0;
    while i < hunk.lines.len() {
        if i + 1 < hunk.lines.len()
            && hunk.lines[i].kind == LineKind::Deletion
            && hunk.lines[i + 1].kind == LineKind::Addition
        {
            let key = (
                hunk.lines[i].content.trim().to_string(),
                hunk.lines[i + 1].content.trim().to_string(),
            );
            if let Some(&id) = id_map.get(&key) {
                out.push(DiffLine {
                    kind: LineKind::DefRef(id),
                    line_number: hunk.lines[i + 1].line_number,
                    content: String::new(),
                });
                i += 2;
                continue;
            }
        }
        out.push(hunk.lines[i].clone());
        i += 1;
    }
    hunk.lines = out;
}

fn compute_root_prefix(commit: &CommitSection) -> Option<String> {
    let mut paths: Vec<&str> = Vec::new();
    for f in &commit.files {
        if f.old_path != "/dev/null" {
            paths.push(&f.old_path);
        }
        if f.new_path != "/dev/null" {
            paths.push(&f.new_path);
        }
    }
    for d in &commit.deleted_files {
        paths.push(&d.path);
    }
    for s in &commit.skipped_files {
        paths.push(&s.path);
    }

    if paths.len() < 2 {
        return None;
    }

    let first_dir = parent_dir_no_slash(paths[0])?;
    let mut common: Vec<&str> = first_dir.split('/').collect();

    for p in &paths[1..] {
        let dir = parent_dir_no_slash(p)?;
        let parts: Vec<&str> = dir.split('/').collect();
        let mut match_len = 0;
        while match_len < common.len()
            && match_len < parts.len()
            && common[match_len] == parts[match_len]
        {
            match_len += 1;
        }
        common.truncate(match_len);
        if common.is_empty() {
            return None;
        }
    }

    let prefix = format!("{}/", common.join("/"));
    let saved = prefix.len().saturating_mul(paths.len());
    let cost = prefix.len() + 6; // "root " + "\n"
    if saved > cost {
        Some(prefix)
    } else {
        None
    }
}

fn parent_dir_no_slash(path: &str) -> Option<&str> {
    path.rsplit_once('/')
        .map(|(d, _)| d)
        .filter(|d| !d.is_empty())
}
