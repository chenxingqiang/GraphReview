mod extract;
mod model;
mod resolve;
mod store;

pub use extract::{index_file, language_for_path};
pub use model::{CallEdge, CodeGraph, Symbol, SymbolKind};
pub use resolve::resolve_calls;
pub use store::GraphStore;

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".graphreview",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
];

pub fn index_repository(root: &Path) -> Result<CodeGraph> {
    let mut symbols = Vec::new();
    let mut pending_calls = Vec::new();

    for entry in WalkDir::new(root).into_iter().filter_entry(|entry| {
        if entry.file_type().is_dir() {
            let name = entry.file_name().to_string_lossy();
            return !SKIP_DIRS.iter().any(|skip| *skip == name);
        }
        true
    }) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if language_for_path(path).is_none() {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let source = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let extracted = index_file(&relative, &source)?;
        pending_calls.extend(extracted.calls);
        symbols.extend(extracted.symbols);
    }

    let edges = resolve_calls(&symbols, &pending_calls);
    Ok(CodeGraph { symbols, edges })
}

pub fn indexed_files(root: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in WalkDir::new(root).into_iter().filter_entry(|entry| {
        if entry.file_type().is_dir() {
            let name = entry.file_name().to_string_lossy();
            return !SKIP_DIRS.iter().any(|skip| *skip == name);
        }
        true
    }) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if language_for_path(path).is_none() {
            continue;
        }
        files.push(
            path.strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/"),
        );
    }
    files.sort();
    Ok(files)
}

pub fn index_paths(root: &Path, files: &[PathBuf]) -> Result<CodeGraph> {
    let mut symbols = Vec::new();
    let mut pending_calls = Vec::new();
    for path in files {
        let absolute = if path.is_absolute() {
            path.clone()
        } else {
            root.join(path)
        };
        if !absolute.exists() || language_for_path(&absolute).is_none() {
            continue;
        }
        let relative = absolute
            .strip_prefix(root)
            .unwrap_or(&absolute)
            .to_string_lossy()
            .replace('\\', "/");
        let source = std::fs::read_to_string(&absolute)?;
        let extracted = index_file(&relative, &source)?;
        pending_calls.extend(extracted.calls);
        symbols.extend(extracted.symbols);
    }
    let edges = resolve_calls(&symbols, &pending_calls);
    Ok(CodeGraph { symbols, edges })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn indexes_python_call_graph_and_tests() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::create_dir_all(dir.path().join("tests")).unwrap();
        fs::write(
            dir.path().join("src/pricing.py"),
            "def calculate_price(amount):\n    return round(amount, 2)\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/invoice.py"),
            "from src.pricing import calculate_price\n\ndef generate_invoice(amount):\n    return calculate_price(amount)\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("tests/test_invoice.py"),
            "from src.invoice import generate_invoice\n\ndef test_invoice_rounding():\n    assert generate_invoice(1.0) == 1.0\n",
        )
        .unwrap();

        let graph = index_repository(dir.path()).unwrap();
        assert!(graph.symbols.iter().any(|s| s.name == "calculate_price"));
        assert!(graph
            .symbols
            .iter()
            .any(|s| s.name == "test_invoice_rounding" && s.kind == SymbolKind::Test));
        assert!(graph.edges.iter().any(|edge| {
            graph.symbol(&edge.caller).map(|s| s.name.as_str()) == Some("generate_invoice")
                && graph.symbol(&edge.callee).map(|s| s.name.as_str()) == Some("calculate_price")
        }));
        assert!(graph.edges.iter().any(|edge| {
            graph.symbol(&edge.caller).map(|s| s.name.as_str()) == Some("test_invoice_rounding")
                && graph.symbol(&edge.callee).map(|s| s.name.as_str()) == Some("generate_invoice")
        }));
    }

    #[test]
    fn indexes_typescript_functions() {
        let extracted = index_file(
            "src/pricing.ts",
            "export function calculatePrice(amount: number): number {\n  return Math.round(amount);\n}\n\nexport function createOrder() {\n  return calculatePrice(1);\n}\n",
        )
        .unwrap();
        assert!(extracted.symbols.iter().any(|s| s.name == "calculatePrice"));
        assert!(extracted
            .calls
            .iter()
            .any(|c| c.caller_name == "createOrder" && c.callee_name == "calculatePrice"));
    }
}
