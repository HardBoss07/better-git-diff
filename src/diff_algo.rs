use crate::model::{DiffLine, Hunk, LineKind};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

const MAX_LCS_CELLS: usize = 200_000;

/// Compute trimmed-line multiset Jaccard similarity in `[0, 100]`.
pub fn jaccard_similarity(old_lines: &[String], new_lines: &[String]) -> u8 {
    if old_lines.is_empty() && new_lines.is_empty() {
        return 100;
    }
    if old_lines.is_empty() || new_lines.is_empty() {
        return 0;
    }

    let mut old_counts: HashMap<&str, usize> = HashMap::new();
    for line in old_lines {
        let t = line.trim();
        if !t.is_empty() {
            *old_counts.entry(t).or_insert(0) += 1;
        }
    }

    let mut new_counts: HashMap<&str, usize> = HashMap::new();
    for line in new_lines {
        let t = line.trim();
        if !t.is_empty() {
            *new_counts.entry(t).or_insert(0) += 1;
        }
    }

    if old_counts.is_empty() && new_counts.is_empty() {
        return 100;
    }

    let mut intersection = 0usize;
    let mut union = 0usize;

    for (k, &oc) in &old_counts {
        let nc = new_counts.get(k).copied().unwrap_or(0);
        intersection += oc.min(nc);
        union += oc.max(nc);
    }
    for (k, &nc) in &new_counts {
        if !old_counts.contains_key(k) {
            union += nc;
        }
    }

    if union == 0 {
        return 100;
    }
    ((intersection * 100) / union) as u8
}

/// Fast FNV-1a hash of normalized lines (ignores `\r` and trailing empty lines).
pub fn hash_normalized_lines(lines: &[String]) -> u64 {
    let mut end = lines.len();
    while end > 0 && lines[end - 1].is_empty() {
        end -= 1;
    }
    let mut hasher = FnvHasher(0xcbf2_9ce4_8422_2325);
    for line in &lines[..end] {
        let stripped = line.strip_suffix('\r').unwrap_or(line);
        stripped.as_bytes().hash(&mut hasher);
        b'\n'.hash(&mut hasher);
    }
    hasher.finish()
}

struct FnvHasher(u64);

impl Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Compute unified-style hunks with `context` lines between two line buffers.
pub fn diff_lines_to_hunks(
    old_lines: &[String],
    new_lines: &[String],
    context: usize,
) -> Vec<Hunk> {
    let ops = compute_edit_ops(old_lines, new_lines);
    group_ops_into_hunks(&ops, old_lines, new_lines, context)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

fn compute_edit_ops(old_lines: &[String], new_lines: &[String]) -> Vec<EditOp> {
    let mut prefix = 0;
    let max_prefix = old_lines.len().min(new_lines.len());
    while prefix < max_prefix && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }

    let mut suffix = 0;
    let old_rem = old_lines.len() - prefix;
    let new_rem = new_lines.len() - prefix;
    let max_suffix = old_rem.min(new_rem);
    while suffix < max_suffix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(old_lines.len().max(new_lines.len()));
    for i in 0..prefix {
        ops.push(EditOp::Equal(i, i));
    }

    let o_mid = &old_lines[prefix..old_lines.len() - suffix];
    let n_mid = &new_lines[prefix..new_lines.len() - suffix];

    if o_mid.is_empty() {
        for j in 0..n_mid.len() {
            ops.push(EditOp::Insert(prefix + j));
        }
    } else if n_mid.is_empty() {
        for i in 0..o_mid.len() {
            ops.push(EditOp::Delete(prefix + i));
        }
    } else if o_mid.len().saturating_mul(n_mid.len()) <= MAX_LCS_CELLS {
        let rows = o_mid.len() + 1;
        let cols = n_mid.len() + 1;
        let mut dp = vec![0u32; rows * cols];

        for i in (0..o_mid.len()).rev() {
            for j in (0..n_mid.len()).rev() {
                dp[i * cols + j] = if o_mid[i] == n_mid[j] {
                    dp[(i + 1) * cols + (j + 1)] + 1
                } else {
                    dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
                };
            }
        }

        let (mut i, mut j) = (0, 0);
        while i < o_mid.len() && j < n_mid.len() {
            if o_mid[i] == n_mid[j] {
                ops.push(EditOp::Equal(prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
                ops.push(EditOp::Delete(prefix + i));
                i += 1;
            } else {
                ops.push(EditOp::Insert(prefix + j));
                j += 1;
            }
        }
        while i < o_mid.len() {
            ops.push(EditOp::Delete(prefix + i));
            i += 1;
        }
        while j < n_mid.len() {
            ops.push(EditOp::Insert(prefix + j));
            j += 1;
        }
    } else {
        // Fallback for very large unmatched middles: emit whole block delete + insert.
        for i in 0..o_mid.len() {
            ops.push(EditOp::Delete(prefix + i));
        }
        for j in 0..n_mid.len() {
            ops.push(EditOp::Insert(prefix + j));
        }
    }

    let old_tail = old_lines.len() - suffix;
    let new_tail = new_lines.len() - suffix;
    for k in 0..suffix {
        ops.push(EditOp::Equal(old_tail + k, new_tail + k));
    }

    ops
}

fn group_ops_into_hunks(
    ops: &[EditOp],
    old_lines: &[String],
    new_lines: &[String],
    context: usize,
) -> Vec<Hunk> {
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| !matches!(op, EditOp::Equal(_, _)))
        .map(|(i, _)| i)
        .collect();

    if changed.is_empty() {
        return Vec::new();
    }

    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut start = changed[0].saturating_sub(context);
    let mut end = (changed[0] + context + 1).min(ops.len());

    for &idx in &changed[1..] {
        let next_start = idx.saturating_sub(context);
        let next_end = (idx + context + 1).min(ops.len());
        if next_start <= end {
            end = next_end;
        } else {
            groups.push((start, end));
            start = next_start;
            end = next_end;
        }
    }
    groups.push((start, end));

    let mut hunks = Vec::with_capacity(groups.len());
    for (g_start, g_end) in groups {
        let mut lines = Vec::new();
        let mut old_start = None;
        let mut new_start = None;
        let mut old_count = 0usize;
        let mut new_count = 0usize;

        for &op in &ops[g_start..g_end] {
            match op {
                EditOp::Equal(oi, ni) => {
                    old_start.get_or_insert(oi + 1);
                    new_start.get_or_insert(ni + 1);
                    old_count += 1;
                    new_count += 1;
                    lines.push(DiffLine {
                        kind: LineKind::Context,
                        line_number: ni + 1,
                        content: new_lines[ni].clone(),
                    });
                }
                EditOp::Delete(oi) => {
                    old_start.get_or_insert(oi + 1);
                    old_count += 1;
                    lines.push(DiffLine {
                        kind: LineKind::Deletion,
                        line_number: oi + 1,
                        content: old_lines[oi].clone(),
                    });
                }
                EditOp::Insert(ni) => {
                    new_start.get_or_insert(ni + 1);
                    new_count += 1;
                    lines.push(DiffLine {
                        kind: LineKind::Addition,
                        line_number: ni + 1,
                        content: new_lines[ni].clone(),
                    });
                }
            }
        }

        let os = old_start.unwrap_or(1);
        let ns = new_start.unwrap_or(1);
        hunks.push(Hunk {
            header: format!("@@ -{os},{old_count} +{ns},{new_count} @@"),
            scope: None,
            old_start: os,
            new_start: ns,
            is_combined: false,
            lines,
        });
    }

    hunks
}

/// Build an inline `old -> new` span replacement when it saves tokens/chars over emitting both lines.
pub fn try_inline_replace(old: &str, new: &str) -> Option<String> {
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
    if old_mid.is_empty() || new_mid.is_empty() {
        return None;
    }

    let head = &old[..prefix];
    let tail = &old[old.len() - suffix..];

    let changed_chars = old_mid.len().max(new_mid.len());
    let total_chars = old.len().max(new.len()).max(1);
    if changed_chars * 100 / total_chars > 55 {
        return None;
    }

    let candidate = format!("{head}{old_mid} -> {new_mid}{tail}");
    if candidate.len() + 3 < old.len() + new.len() {
        Some(candidate)
    } else {
        None
    }
}
