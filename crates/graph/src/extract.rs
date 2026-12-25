use crate::model::{is_test_symbol, symbol_id, ExtractedFile, PendingCall, Symbol, SymbolKind};
use anyhow::{anyhow, Result};
use std::path::Path;
use tree_sitter::{Language, Node, Parser};

pub fn language_for_path(path: &Path) -> Option<&'static str> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("py") => Some("python"),
        Some("ts") => Some("typescript"),
        Some("tsx") => Some("tsx"),
        Some("js") | Some("jsx") | Some("mjs") | Some("cjs") => Some("javascript"),
        _ => None,
    }
}

pub fn index_file(relative_path: &str, source: &str) -> Result<ExtractedFile> {
    let language_name = language_for_path(Path::new(relative_path))
        .ok_or_else(|| anyhow!("unsupported language for {relative_path}"))?;
    let language = language_for(language_name)?;
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .map_err(|err| anyhow!("failed to load {language_name} grammar: {err}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("failed to parse {relative_path}"))?;

    let mut symbols = Vec::new();
    let mut calls = Vec::new();
    walk(
        tree.root_node(),
        source,
        relative_path,
        language_name,
        None,
        &mut symbols,
        &mut calls,
    );
    Ok(ExtractedFile { symbols, calls })
}

fn language_for(name: &str) -> Result<Language> {
    let language = match name {
        "python" => tree_sitter_python::LANGUAGE.into(),
        "typescript" | "javascript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        other => return Err(anyhow!("unknown language {other}")),
    };
    Ok(language)
}

fn walk(
    node: Node,
    source: &str,
    file: &str,
    language: &str,
    current: Option<&Symbol>,
    symbols: &mut Vec<Symbol>,
    calls: &mut Vec<PendingCall>,
) {
    let mut next_current = current.cloned();

    if let Some(symbol) = symbol_from_node(node, source, file, language) {
        next_current = Some(symbol.clone());
        symbols.push(symbol);
    }

    if let Some(callee_name) = call_name(node, source, language) {
        if let Some(caller) = next_current.as_ref() {
            calls.push(PendingCall {
                caller_id: caller.id.clone(),
                caller_name: caller.name.clone(),
                caller_file: caller.file.clone(),
                callee_name,
            });
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(
            child,
            source,
            file,
            language,
            next_current.as_ref(),
            symbols,
            calls,
        );
    }
}

fn symbol_from_node(node: Node, source: &str, file: &str, language: &str) -> Option<Symbol> {
    let kind = node.kind();
    let (name_node, symbol_kind) = match (language, kind) {
        ("python", "function_definition") => {
            (node.child_by_field_name("name")?, SymbolKind::Function)
        }
        ("python", "class_definition") => (node.child_by_field_name("name")?, SymbolKind::Class),
        (_, "function_declaration") => (node.child_by_field_name("name")?, SymbolKind::Function),
        (_, "method_definition") => (node.child_by_field_name("name")?, SymbolKind::Method),
        (_, "class_declaration") => (node.child_by_field_name("name")?, SymbolKind::Class),
        (_, "lexical_declaration") | (_, "variable_declaration") => {
            return function_from_binding(node, source, file, language);
        }
        _ => return None,
    };

    let name = name_node.utf8_text(source.as_bytes()).ok()?.to_string();
    Some(make_symbol(file, language, name, symbol_kind, node))
}

fn function_from_binding(node: Node, source: &str, file: &str, language: &str) -> Option<Symbol> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "variable_declarator" {
            continue;
        }
        let name_node = child.child_by_field_name("name")?;
        let value = child.child_by_field_name("value")?;
        if value.kind() != "arrow_function"
            && value.kind() != "function"
            && value.kind() != "function_expression"
        {
            continue;
        }
        let name = name_node.utf8_text(source.as_bytes()).ok()?.to_string();
        return Some(make_symbol(
            file,
            language,
            name,
            SymbolKind::Function,
            child,
        ));
    }
    None
}

fn make_symbol(
    file: &str,
    language: &str,
    name: String,
    mut kind: SymbolKind,
    node: Node,
) -> Symbol {
    if is_test_symbol(file, &name) {
        kind = SymbolKind::Test;
    } else if kind == SymbolKind::Function
        && file.ends_with(".py")
        && node.parent().map(|p| p.kind()) == Some("block")
    {
        if let Some(parent) = node.parent().and_then(|block| block.parent()) {
            if parent.kind() == "class_definition" {
                kind = SymbolKind::Method;
            }
        }
    }
    let start_line = node.start_position().row as u32 + 1;
    let end_line = node.end_position().row as u32 + 1;
    Symbol {
        id: symbol_id(file, &name, start_line),
        name,
        kind,
        file: file.to_string(),
        start_line,
        end_line,
        language: language.to_string(),
    }
}

fn call_name(node: Node, source: &str, language: &str) -> Option<String> {
    let function = match (language, node.kind()) {
        ("python", "call") => node.child_by_field_name("function")?,
        (_, "call_expression") => node.child_by_field_name("function")?,
        _ => return None,
    };
    callee_identifier(function, source)
}

fn callee_identifier(node: Node, source: &str) -> Option<String> {
    match node.kind() {
        "identifier" | "property_identifier" | "type_identifier" => {
            Some(node.utf8_text(source.as_bytes()).ok()?.to_string())
        }
        "attribute" => {
            let attr = node.child_by_field_name("attribute")?;
            Some(attr.utf8_text(source.as_bytes()).ok()?.to_string())
        }
        "member_expression" => {
            let prop = node.child_by_field_name("property")?;
            Some(prop.utf8_text(source.as_bytes()).ok()?.to_string())
        }
        _ => {
            let mut cursor = node.walk();
            let children: Vec<_> = node.children(&mut cursor).collect();
            children
                .iter()
                .rev()
                .find_map(|child| callee_identifier(*child, source))
        }
    }
}
