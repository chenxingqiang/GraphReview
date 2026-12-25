use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Function,
    Method,
    Class,
    Test,
    Module,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub id: String,
    pub name: String,
    pub kind: SymbolKind,
    pub file: String,
    pub start_line: u32,
    pub end_line: u32,
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallEdge {
    pub caller: String,
    pub callee: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CodeGraph {
    pub symbols: Vec<Symbol>,
    pub edges: Vec<CallEdge>,
}

#[derive(Debug, Clone)]
pub struct PendingCall {
    pub caller_id: String,
    pub caller_name: String,
    pub caller_file: String,
    pub callee_name: String,
}

#[derive(Debug, Clone)]
pub struct ExtractedFile {
    pub symbols: Vec<Symbol>,
    pub calls: Vec<PendingCall>,
}

impl CodeGraph {
    pub fn symbol(&self, id: &str) -> Option<&Symbol> {
        self.symbols.iter().find(|symbol| symbol.id == id)
    }

    pub fn symbols_named(&self, name: &str) -> Vec<&Symbol> {
        self.symbols
            .iter()
            .filter(|symbol| symbol.name == name)
            .collect()
    }

    pub fn symbol_at(&self, file: &str, line: u32) -> Option<&Symbol> {
        self.symbols
            .iter()
            .filter(|symbol| {
                symbol.file == file && symbol.start_line <= line && line <= symbol.end_line
            })
            .min_by_key(|symbol| symbol.end_line - symbol.start_line)
    }
}

pub fn symbol_id(file: &str, name: &str, start_line: u32) -> String {
    format!("{file}::{name}::{start_line}")
}

pub fn is_test_symbol(file: &str, name: &str) -> bool {
    let file_name = file.rsplit('/').next().unwrap_or(file);
    let in_test_file = file.contains("/tests/")
        || file.starts_with("tests/")
        || file_name.starts_with("test_")
        || file_name.ends_with("_test.py")
        || file_name.ends_with(".test.ts")
        || file_name.ends_with(".test.tsx")
        || file_name.ends_with(".spec.ts")
        || file_name.ends_with(".spec.tsx")
        || file_name.ends_with(".test.js");
    if !in_test_file {
        return false;
    }
    name.starts_with("test_") || name.starts_with("test")
}
