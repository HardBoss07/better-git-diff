use crate::diff_algo::{diff_lines_to_hunks, hash_normalized_lines, jaccard_similarity};
use crate::model::{CommitSection, DirDelete, DirMove, FileDiff, FileStatus, LineKind};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

const FUZZY_RENAME_THRESHOLD: u8 = 55;
const MIN_DIR_COLLAPSE: usize = 2;

pub fn detect_renames_and_collapse(commit: &mut CommitSection, context: usize) {
    detect_exact_and_fuzzy_renames(commit, context);
    detect_duplicate_adds(commit);
    collapse_dir_moves(commit);
}

pub fn collapse_dir_deletes(commit: &mut CommitSection) {
    if commit.deleted_files.len() < MIN_DIR_COLLAPSE {
        return;
    }

    let mut by_dir: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (idx, entry) in commit.deleted_files.iter().enumerate() {
        let dir = parent_dir(&entry.path);
        by_dir.entry(dir).or_default().push((idx, entry.lines));
    }

    let mut removed_indices = HashSet::new();
    for (dir, items) in by_dir {
        if items.len() >= MIN_DIR_COLLAPSE && !dir.is_empty() {
            let total_lines = items.iter().map(|(_, l)| *l).sum();
            commit.dir_deletes.push(DirDelete {
                dir,
                file_count: items.len(),
                total_lines,
            });
            for (idx, _) in items {
                removed_indices.insert(idx);
            }
        }
    }

    if !removed_indices.is_empty() {
        let mut keep = Vec::with_capacity(commit.deleted_files.len() - removed_indices.len());
        for (idx, entry) in commit.deleted_files.drain(..).enumerate() {
            if !removed_indices.contains(&idx) {
                keep.push(entry);
            }
        }
        commit.deleted_files = keep;
    }
}

fn detect_exact_and_fuzzy_renames(commit: &mut CommitSection, context: usize) {
    let del_indices: Vec<usize> = commit
        .files
        .iter()
        .enumerate()
        .filter(|(_, f)| f.status == FileStatus::Deleted && !f.hunks.is_empty())
        .map(|(i, _)| i)
        .collect();

    let add_indices: Vec<usize> = commit
        .files
        .iter()
        .enumerate()
        .filter(|(_, f)| f.status == FileStatus::Added && !f.hunks.is_empty())
        .map(|(i, _)| i)
        .collect();

    if del_indices.is_empty() || add_indices.is_empty() {
        return;
    }

    let mut del_lines: HashMap<usize, Vec<String>> = HashMap::new();
    let mut add_by_hash: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut add_lines: HashMap<usize, Vec<String>> = HashMap::new();

    for &di in &del_indices {
        del_lines.insert(
            di,
            extract_content_lines(&commit.files[di], LineKind::Deletion),
        );
    }
    for &ai in &add_indices {
        let lines = extract_content_lines(&commit.files[ai], LineKind::Addition);
        let h = hash_normalized_lines(&lines);
        add_by_hash.entry(h).or_default().push(ai);
        add_lines.insert(ai, lines);
    }

    let mut matched_dels = HashSet::new();
    let mut matched_adds = HashSet::new();
    let mut merged: Vec<FileDiff> = Vec::new();

    // Pass 1: exact normalized-content matches (O(N)).
    for &di in &del_indices {
        let Some(d_buf) = del_lines.get(&di) else {
            continue;
        };
        if d_buf.is_empty() {
            continue;
        }
        let h = hash_normalized_lines(d_buf);
        let Some(candidates) = add_by_hash.get_mut(&h) else {
            continue;
        };
        while let Some(ai) = candidates.pop() {
            if matched_adds.contains(&ai) {
                continue;
            }
            if let Some(a_buf) = add_lines.get(&ai) {
                if d_buf == a_buf || d_buf.len() == a_buf.len() {
                    matched_dels.insert(di);
                    matched_adds.insert(ai);
                    let old_file = &commit.files[di];
                    let new_file = &commit.files[ai];
                    merged.push(FileDiff {
                        old_path: old_file.old_path.clone(),
                        new_path: new_file.new_path.clone(),
                        status: FileStatus::Renamed(Some(100)),
                        old_mode: old_file.old_mode.clone(),
                        new_mode: new_file.new_mode.clone(),
                        raw_headers: new_file.raw_headers.clone(),
                        hunks: Vec::new(),
                        additions: 0,
                        deletions: 0,
                        size_bytes: new_file.size_bytes,
                    });
                    break;
                }
            }
        }
    }

    // Pass 2: fuzzy renames with edits via trimmed-line Jaccard similarity.
    let remaining_dels: Vec<usize> = del_indices
        .into_iter()
        .filter(|i| !matched_dels.contains(i))
        .collect();
    let remaining_adds: Vec<usize> = add_indices
        .into_iter()
        .filter(|i| !matched_adds.contains(i))
        .collect();

    for di in remaining_dels {
        let Some(d_buf) = del_lines.get(&di) else {
            continue;
        };
        if d_buf.len() < 3 {
            continue;
        }
        let d_base = file_name(&commit.files[di].old_path);
        let mut best: Option<(usize, u8)> = None;

        for &ai in &remaining_adds {
            if matched_adds.contains(&ai) {
                continue;
            }
            let Some(a_buf) = add_lines.get(&ai) else {
                continue;
            };
            let min_len = d_buf.len().min(a_buf.len());
            let max_len = d_buf.len().max(a_buf.len());
            if max_len == 0 || (min_len * 100) / max_len < 40 {
                continue;
            }
            let mut score = jaccard_similarity(d_buf, a_buf);
            if d_base == file_name(&commit.files[ai].new_path) {
                score = score.saturating_add(5).min(99);
            }
            if score >= FUZZY_RENAME_THRESHOLD && best.is_none_or(|(_, s)| score > s) {
                best = Some((ai, score));
            }
        }

        if let Some((ai, score)) = best {
            let Some(a_buf) = add_lines.get(&ai) else {
                continue;
            };
            matched_dels.insert(di);
            matched_adds.insert(ai);
            let hunks = diff_lines_to_hunks(d_buf, a_buf, context);
            let (additions, deletions) = count_hunk_changes(&hunks);
            let old_file = &commit.files[di];
            let new_file = &commit.files[ai];
            merged.push(FileDiff {
                old_path: old_file.old_path.clone(),
                new_path: new_file.new_path.clone(),
                status: FileStatus::Renamed(Some(score)),
                old_mode: old_file.old_mode.clone(),
                new_mode: new_file.new_mode.clone(),
                raw_headers: new_file.raw_headers.clone(),
                hunks,
                additions,
                deletions,
                size_bytes: new_file.size_bytes,
            });
        }
    }

    if !merged.is_empty() {
        let mut keep = Vec::with_capacity(
            commit.files.len() - matched_dels.len() - matched_adds.len() + merged.len(),
        );
        for (idx, file) in commit.files.drain(..).enumerate() {
            if !matched_dels.contains(&idx) && !matched_adds.contains(&idx) {
                keep.push(file);
            }
        }
        keep.extend(merged);
        commit.files = keep;
    }
}

fn detect_duplicate_adds(commit: &mut CommitSection) {
    let mut first_seen: HashMap<u64, String> = HashMap::new();

    for file in &mut commit.files {
        if file.status != FileStatus::Added || file.hunks.is_empty() {
            continue;
        }
        let lines = extract_content_lines(file, LineKind::Addition);
        if lines.len() < 3 {
            continue;
        }
        let h = hash_normalized_lines(&lines);
        if let Some(orig_path) = first_seen.get(&h) {
            file.old_path = orig_path.clone();
            file.status = FileStatus::Copied(Some(100));
            file.hunks.clear();
            file.additions = 0;
            file.deletions = 0;
        } else {
            first_seen.insert(h, file.new_path.clone());
        }
    }
}

fn collapse_dir_moves(commit: &mut CommitSection) {
    let mut by_pair: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();

    for (idx, file) in commit.files.iter().enumerate() {
        if file.status == FileStatus::Renamed(Some(100)) && file.hunks.is_empty() {
            let old_dir = parent_dir(&file.old_path);
            let new_dir = parent_dir(&file.new_path);
            if old_dir != new_dir && !old_dir.is_empty() && !new_dir.is_empty() {
                by_pair.entry((old_dir, new_dir)).or_default().push(idx);
            }
        }
    }

    let mut removed = HashSet::new();
    for ((old_dir, new_dir), indices) in by_pair {
        if indices.len() >= MIN_DIR_COLLAPSE {
            commit.dir_moves.push(DirMove {
                old_dir,
                new_dir,
                file_count: indices.len(),
            });
            for idx in indices {
                removed.insert(idx);
            }
        }
    }

    if !removed.is_empty() {
        let mut keep = Vec::with_capacity(commit.files.len() - removed.len());
        for (idx, file) in commit.files.drain(..).enumerate() {
            if !removed.contains(&idx) {
                keep.push(file);
            }
        }
        commit.files = keep;
    }
}

fn extract_content_lines(file: &FileDiff, kind: LineKind) -> Vec<String> {
    let mut out = Vec::new();
    for hunk in &file.hunks {
        for line in &hunk.lines {
            if line.kind == kind {
                out.push(line.content.clone());
            }
        }
    }
    out
}

fn count_hunk_changes(hunks: &[crate::model::Hunk]) -> (usize, usize) {
    let mut add = 0usize;
    let mut del = 0usize;
    for h in hunks {
        for l in &h.lines {
            match l.kind {
                LineKind::Addition => add += 1,
                LineKind::Deletion => del += 1,
                _ => {}
            }
        }
    }
    (add, del)
}

fn parent_dir(path: &str) -> String {
    let norm = path.replace('\\', "/");
    match norm.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/"),
        None => String::new(),
    }
}

fn file_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}
