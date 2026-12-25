use crate::model::{LockChange, LockSummary};
use std::collections::BTreeMap;

/// Summarize changed packages from the raw `+`/`-`/context lines of a lockfile diff.
pub fn summarize_lockfile(path: &str, lines: &[(char, &str)]) -> LockSummary {
    let lower = path.to_ascii_lowercase();
    let changes = if lower.ends_with("cargo.lock") {
        parse_cargo_lock(lines)
    } else if lower.ends_with("package-lock.json") || lower.ends_with("-lock.json") {
        parse_json_lock(lines)
    } else {
        parse_generic_lock(lines)
    };

    LockSummary {
        path: path.to_string(),
        changes,
    }
}

fn parse_cargo_lock(lines: &[(char, &str)]) -> Vec<LockChange> {
    let mut removed: BTreeMap<String, String> = BTreeMap::new();
    let mut added: BTreeMap<String, String> = BTreeMap::new();

    let mut pending_name: Option<String> = None;

    for &(kind, raw) in lines {
        let trimmed = raw.trim();
        if trimmed == "[[package]]" {
            pending_name = None;
            continue;
        }
        if let Some(val) = extract_quoted_kv(trimmed, "name") {
            pending_name = Some(val.to_string());
            continue;
        }
        if let Some(ver) = extract_quoted_kv(trimmed, "version") {
            if let Some(name) = pending_name.as_deref() {
                match kind {
                    '-' => {
                        removed.insert(name.to_string(), ver.to_string());
                    }
                    '+' => {
                        added.insert(name.to_string(), ver.to_string());
                    }
                    _ => {}
                }
            }
        }
    }

    reconcile_package_maps(removed, added)
}

fn parse_json_lock(lines: &[(char, &str)]) -> Vec<LockChange> {
    let mut removed: BTreeMap<String, String> = BTreeMap::new();
    let mut added: BTreeMap<String, String> = BTreeMap::new();
    let mut current_pkg: Option<String> = None;

    for &(kind, raw) in lines {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix('"') {
            if let Some((key, after)) = rest.split_once("\":") {
                if after.trim().starts_with('{') {
                    let pkg = key.rsplit("node_modules/").next().unwrap_or(key);
                    current_pkg = Some(pkg.to_string());
                    continue;
                }
                if key == "version" {
                    if let Some(ver) = after
                        .trim()
                        .trim_end_matches(',')
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                    {
                        if let Some(pkg) = current_pkg.as_deref() {
                            match kind {
                                '-' => {
                                    removed.insert(pkg.to_string(), ver.to_string());
                                }
                                '+' => {
                                    added.insert(pkg.to_string(), ver.to_string());
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    reconcile_package_maps(removed, added)
}

fn parse_generic_lock(lines: &[(char, &str)]) -> Vec<LockChange> {
    let mut removed: BTreeMap<String, String> = BTreeMap::new();
    let mut added: BTreeMap<String, String> = BTreeMap::new();

    for &(kind, raw) in lines {
        if kind != '+' && kind != '-' {
            continue;
        }
        let trimmed = raw.trim();
        if let Some(ver) = extract_quoted_kv(trimmed, "version") {
            let key = "pkg".to_string();
            if kind == '-' {
                removed.entry(key).or_insert_with(|| ver.to_string());
            } else {
                added.entry(key).or_insert_with(|| ver.to_string());
            }
            continue;
        }
        // Handle `name@1.2.3:` or `name: 1.2.3` style entries (pnpm / yarn).
        let cleaned = trimmed
            .trim_end_matches(':')
            .trim_matches('"')
            .trim_matches('\'');
        if let Some((name, ver)) = cleaned.rsplit_once('@') {
            if !name.is_empty() && ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let target = if kind == '-' {
                    &mut removed
                } else {
                    &mut added
                };
                target.insert(name.to_string(), ver.to_string());
            }
        }
    }

    reconcile_package_maps(removed, added)
}

fn reconcile_package_maps(
    mut removed: BTreeMap<String, String>,
    mut added: BTreeMap<String, String>,
) -> Vec<LockChange> {
    let mut changes = Vec::new();
    let mut matched = Vec::new();

    for (name, old_ver) in &removed {
        if let Some(new_ver) = added.remove(name) {
            matched.push(name.clone());
            if old_ver != &new_ver {
                changes.push(LockChange::Updated {
                    name: name.clone(),
                    old_version: old_ver.clone(),
                    new_version: new_ver,
                });
            }
        }
    }
    for name in matched {
        removed.remove(&name);
    }

    for (name, version) in added {
        changes.push(LockChange::Added { name, version });
    }
    for (name, version) in removed {
        changes.push(LockChange::Removed { name, version });
    }

    changes
}

fn extract_quoted_kv<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    rest.strip_prefix('"')?.strip_suffix('"')
}
