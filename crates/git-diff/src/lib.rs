use anyhow::{anyhow, Context, Result};
use graphreview_graph::{index_file, language_for_path, CodeGraph, Symbol};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Deleted,
    Modified,
    Renamed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    pub status: FileStatus,
    pub added_lines: Vec<u32>,
    pub deleted_lines: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolChange {
    Added,
    Deleted,
    Modified,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangedSymbol {
    pub name: String,
    pub file: String,
    pub start_line: u32,
    pub end_line: u32,
    pub change: SymbolChange,
    pub head_id: Option<String>,
    pub base_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffReport {
    pub repo_root: String,
    pub base: String,
    pub head: String,
    pub merge_base: String,
    pub files: Vec<ChangedFile>,
    pub symbols: Vec<ChangedSymbol>,
}

pub fn analyze_diff(repo: &Path, base: &str, head: &str) -> Result<DiffReport> {
    let repo_root = git_root(repo)?;
    let merge_base = git_merge_base(&repo_root, base, head)?;
    let files = changed_files(&repo_root, &merge_base, head)?;
    let symbols = changed_symbols(&repo_root, &merge_base, head, &files)?;
    Ok(DiffReport {
        repo_root: repo_root.to_string_lossy().to_string(),
        base: base.to_string(),
        head: head.to_string(),
        merge_base,
        files,
        symbols,
    })
}

pub fn analyze_patch(repo: &Path, patch: &str) -> Result<DiffReport> {
    let repo_root = git_root(repo)?;
    let line_map = parse_changed_lines(patch);
    let mut files = Vec::new();
    for (path, (added_lines, deleted_lines)) in line_map {
        let status = if added_lines.is_empty() {
            FileStatus::Deleted
        } else if deleted_lines.is_empty() {
            FileStatus::Added
        } else {
            FileStatus::Modified
        };
        files.push(ChangedFile {
            path,
            status,
            added_lines,
            deleted_lines,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let head = git(&repo_root, &["rev-parse", "HEAD"])
        .unwrap_or_else(|_| "WORKTREE".into())
        .trim()
        .to_string();
    let symbols = changed_symbols_from_worktree(&repo_root, &files)?;
    Ok(DiffReport {
        repo_root: repo_root.to_string_lossy().to_string(),
        base: "DIFF".into(),
        head,
        merge_base: "DIFF".into(),
        files,
        symbols,
    })
}

pub fn git_root(start: &Path) -> Result<PathBuf> {
    let output = git(start, &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(output.trim()))
}

fn git_merge_base(repo: &Path, base: &str, head: &str) -> Result<String> {
    let output = git(repo, &["merge-base", base, head])?;
    Ok(output.trim().to_string())
}

fn changed_files(repo: &Path, merge_base: &str, head: &str) -> Result<Vec<ChangedFile>> {
    let name_status = git(repo, &["diff", "--name-status", merge_base, head])?;
    let patch = git(repo, &["diff", "-U0", merge_base, head])?;
    let line_map = parse_changed_lines(&patch);

    let mut files = Vec::new();
    for line in name_status.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let status_token = parts.next().unwrap_or_default();
        let status = if status_token.starts_with('A') {
            FileStatus::Added
        } else if status_token.starts_with('D') {
            FileStatus::Deleted
        } else if status_token.starts_with('R') {
            FileStatus::Renamed
        } else {
            FileStatus::Modified
        };
        let path = if status == FileStatus::Renamed {
            parts.nth(1).unwrap_or_default().to_string()
        } else {
            parts.next().unwrap_or_default().to_string()
        };
        let (added_lines, deleted_lines) = line_map.get(&path).cloned().unwrap_or_default();
        files.push(ChangedFile {
            path,
            status,
            added_lines,
            deleted_lines,
        });
    }
    Ok(files)
}

pub fn parse_changed_lines(patch: &str) -> HashMap<String, (Vec<u32>, Vec<u32>)> {
    let mut map: HashMap<String, (BTreeSet<u32>, BTreeSet<u32>)> = HashMap::new();
    let mut current: Option<String> = None;
    let mut old_line = 0u32;
    let mut new_line = 0u32;

    for line in patch.lines() {
        if let Some(path) = line.strip_prefix("+++ b/") {
            current = Some(path.to_string());
            continue;
        }
        if line.starts_with("+++ /dev/null") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@") {
            if let Some((old_start, new_start)) = parse_hunk_header(rest) {
                old_line = old_start;
                new_line = new_start;
            }
            continue;
        }
        let Some(path) = current.as_ref() else {
            continue;
        };
        let entry = map.entry(path.clone()).or_default();
        if let Some(text) = line.strip_prefix('+') {
            if !line.starts_with("+++") {
                let _ = text;
                entry.0.insert(new_line);
                new_line += 1;
            }
        } else if let Some(text) = line.strip_prefix('-') {
            if !line.starts_with("---") {
                let _ = text;
                entry.1.insert(old_line);
                old_line += 1;
            }
        } else if line.starts_with(' ') || line.is_empty() {
            old_line += 1;
            new_line += 1;
        }
    }

    map.into_iter()
        .map(|(path, (added, deleted))| {
            (
                path,
                (added.into_iter().collect(), deleted.into_iter().collect()),
            )
        })
        .collect()
}

fn parse_hunk_header(header: &str) -> Option<(u32, u32)> {
    // Example: " -12,0 +13,2 @@"
    let cleaned = header.trim().trim_end_matches('@').trim();
    let mut parts = cleaned.split_whitespace();
    let old = parts.next()?.trim_start_matches('-');
    let new = parts.next()?.trim_start_matches('+');
    let old_start = old.split(',').next()?.parse().ok()?;
    let new_start = new.split(',').next()?.parse().ok()?;
    Some((old_start, new_start))
}

fn changed_symbols(
    repo: &Path,
    merge_base: &str,
    head: &str,
    files: &[ChangedFile],
) -> Result<Vec<ChangedSymbol>> {
    let mut changed = Vec::new();
    for file in files {
        if language_for_path(Path::new(&file.path)).is_none() {
            continue;
        }
        let head_symbols = symbols_at_ref(repo, head, &file.path).unwrap_or_default();
        let base_symbols = symbols_at_ref(repo, merge_base, &file.path).unwrap_or_default();

        let mut seen_head = BTreeSet::new();
        for symbol in &head_symbols {
            let overlaps_add = file
                .added_lines
                .iter()
                .any(|line| symbol.start_line <= *line && *line <= symbol.end_line);
            let base_match = base_symbols
                .iter()
                .find(|candidate| candidate.name == symbol.name);
            let change = match (base_match, overlaps_add, file.status) {
                (None, true, _) | (None, _, FileStatus::Added) => SymbolChange::Added,
                (Some(_), true, _) => SymbolChange::Modified,
                _ => continue,
            };
            seen_head.insert(symbol.name.clone());
            changed.push(ChangedSymbol {
                name: symbol.name.clone(),
                file: file.path.clone(),
                start_line: symbol.start_line,
                end_line: symbol.end_line,
                change,
                head_id: Some(symbol.id.clone()),
                base_id: base_match.map(|item| item.id.clone()),
            });
        }

        for symbol in &base_symbols {
            if seen_head.contains(&symbol.name) {
                continue;
            }
            let overlaps_delete = file
                .deleted_lines
                .iter()
                .any(|line| symbol.start_line <= *line && *line <= symbol.end_line);
            if overlaps_delete || file.status == FileStatus::Deleted {
                changed.push(ChangedSymbol {
                    name: symbol.name.clone(),
                    file: file.path.clone(),
                    start_line: symbol.start_line,
                    end_line: symbol.end_line,
                    change: SymbolChange::Deleted,
                    head_id: None,
                    base_id: Some(symbol.id.clone()),
                });
            }
        }
    }
    changed = innermost_symbols(changed);
    changed.sort_by(|a, b| a.file.cmp(&b.file).then(a.start_line.cmp(&b.start_line)));
    Ok(changed)
}

fn changed_symbols_from_worktree(repo: &Path, files: &[ChangedFile]) -> Result<Vec<ChangedSymbol>> {
    let mut changed = Vec::new();
    for file in files {
        if language_for_path(Path::new(&file.path)).is_none() {
            continue;
        }
        let path = repo.join(&file.path);
        if !path.exists() {
            continue;
        }
        let source = std::fs::read_to_string(&path)?;
        let symbols = index_file(&file.path, &source)?.symbols;
        for symbol in symbols {
            let overlaps = file
                .added_lines
                .iter()
                .any(|line| symbol.start_line <= *line && *line <= symbol.end_line);
            if overlaps {
                changed.push(ChangedSymbol {
                    name: symbol.name.clone(),
                    file: file.path.clone(),
                    start_line: symbol.start_line,
                    end_line: symbol.end_line,
                    change: if file.status == FileStatus::Added {
                        SymbolChange::Added
                    } else {
                        SymbolChange::Modified
                    },
                    head_id: Some(symbol.id.clone()),
                    base_id: None,
                });
            }
        }
    }
    changed = innermost_symbols(changed);
    changed.sort_by(|a, b| a.file.cmp(&b.file).then(a.start_line.cmp(&b.start_line)));
    Ok(changed)
}

fn innermost_symbols(symbols: Vec<ChangedSymbol>) -> Vec<ChangedSymbol> {
    symbols
        .iter()
        .filter(|symbol| {
            let enclosing_class = symbol
                .name
                .chars()
                .next()
                .map(|ch| ch.is_uppercase())
                .unwrap_or(false);
            !enclosing_class
                || !symbols.iter().any(|other| {
                    other.file == symbol.file
                        && other.start_line >= symbol.start_line
                        && other.end_line <= symbol.end_line
                        && (other.start_line > symbol.start_line
                            || other.end_line < symbol.end_line)
                })
        })
        .cloned()
        .collect()
}

fn symbols_at_ref(repo: &Path, rev: &str, path: &str) -> Result<Vec<Symbol>> {
    let source = git(repo, &["show", &format!("{rev}:{path}")])?;
    Ok(index_file(path, &source)?.symbols)
}

pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .with_context(|| format!("failed to run git {}", args.join(" ")))?;
    if !output.status.success() {
        return Err(anyhow!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

pub fn map_changed_symbols_to_graph<'a>(
    diff: &DiffReport,
    graph: &'a CodeGraph,
) -> Vec<&'a Symbol> {
    let mut mapped = Vec::new();
    for changed in &diff.symbols {
        if let Some(id) = &changed.head_id {
            if let Some(symbol) = graph.symbol(id) {
                mapped.push(symbol);
                continue;
            }
        }
        if let Some(symbol) = graph
            .symbols
            .iter()
            .find(|symbol| symbol.file == changed.file && symbol.name == changed.name)
        {
            mapped.push(symbol);
        }
    }
    mapped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unified_hunk_lines() {
        let patch = "\
diff --git a/src/pricing.py b/src/pricing.py
--- a/src/pricing.py
+++ b/src/pricing.py
@@ -2,1 +2,1 @@
-    return round(amount, 2)
+    return int(amount * 100) / 100
";
        let map = parse_changed_lines(patch);
        let (added, deleted) = map.get("src/pricing.py").unwrap();
        assert_eq!(added, &vec![2]);
        assert_eq!(deleted, &vec![2]);
    }
}
