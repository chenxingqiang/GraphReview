use crate::model::{CallEdge, CodeGraph, Symbol, SymbolKind};
use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;

pub struct GraphStore {
    conn: Connection,
}

impl GraphStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS symbols (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                file TEXT NOT NULL,
                start_line INTEGER NOT NULL,
                end_line INTEGER NOT NULL,
                language TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS edges (
                caller TEXT NOT NULL,
                callee TEXT NOT NULL,
                PRIMARY KEY (caller, callee)
            );
            ",
        )?;
        Ok(Self { conn })
    }

    pub fn save(&self, graph: &CodeGraph) -> Result<()> {
        self.conn.execute("DELETE FROM edges", [])?;
        self.conn.execute("DELETE FROM symbols", [])?;
        let mut insert_symbol = self.conn.prepare(
            "INSERT INTO symbols (id, name, kind, file, start_line, end_line, language)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for symbol in &graph.symbols {
            insert_symbol.execute(params![
                symbol.id,
                symbol.name,
                kind_to_str(symbol.kind),
                symbol.file,
                symbol.start_line,
                symbol.end_line,
                symbol.language
            ])?;
        }
        let mut insert_edge = self
            .conn
            .prepare("INSERT OR IGNORE INTO edges (caller, callee) VALUES (?1, ?2)")?;
        for edge in &graph.edges {
            insert_edge.execute(params![edge.caller, edge.callee])?;
        }
        Ok(())
    }

    pub fn load(&self) -> Result<CodeGraph> {
        let mut symbol_stmt = self
            .conn
            .prepare("SELECT id, name, kind, file, start_line, end_line, language FROM symbols")?;
        let symbols = symbol_stmt
            .query_map([], |row| {
                Ok(Symbol {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    kind: kind_from_str(&row.get::<_, String>(2)?),
                    file: row.get(3)?,
                    start_line: row.get(4)?,
                    end_line: row.get(5)?,
                    language: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut edge_stmt = self.conn.prepare("SELECT caller, callee FROM edges")?;
        let edges = edge_stmt
            .query_map([], |row| {
                Ok(CallEdge {
                    caller: row.get(0)?,
                    callee: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(CodeGraph { symbols, edges })
    }
}

fn kind_to_str(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Function => "function",
        SymbolKind::Method => "method",
        SymbolKind::Class => "class",
        SymbolKind::Test => "test",
        SymbolKind::Module => "module",
    }
}

fn kind_from_str(value: &str) -> SymbolKind {
    match value {
        "method" => SymbolKind::Method,
        "class" => SymbolKind::Class,
        "test" => SymbolKind::Test,
        "module" => SymbolKind::Module,
        _ => SymbolKind::Function,
    }
}
