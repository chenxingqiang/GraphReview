use anyhow::Result;
use graphreview_graph::{CodeGraph, Symbol, SymbolKind};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactNode {
    pub id: String,
    pub name: String,
    pub kind: SymbolKind,
    pub file: String,
    pub start_line: u32,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactEdge {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactReport {
    pub modified: Vec<Symbol>,
    pub direct_callers: Vec<Symbol>,
    pub transitive_callers: Vec<Symbol>,
    pub dependencies: Vec<Symbol>,
    pub related_tests: Vec<Symbol>,
    pub affected_modules: Vec<String>,
    pub nodes: Vec<ImpactNode>,
    pub edges: Vec<ImpactEdge>,
    pub selected_tests: Vec<SelectedTest>,
    pub paths: Vec<ImpactPath>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactPath {
    pub from: String,
    pub to: String,
    pub symbols: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectedTest {
    pub id: String,
    pub name: String,
    pub file: String,
    pub command_hint: String,
}

pub fn analyze_impact(
    graph: &CodeGraph,
    modified: &[Symbol],
    max_depth: usize,
) -> Result<ImpactReport> {
    let callers_index = reverse_index(graph);
    let callees_index = forward_index(graph);

    let modified_ids: HashSet<String> = modified.iter().map(|symbol| symbol.id.clone()).collect();
    let mut direct_callers = Vec::new();
    let mut transitive_callers = Vec::new();
    let mut related_tests = Vec::new();
    let mut seen_callers = HashSet::new();

    for symbol in modified {
        if let Some(parents) = callers_index.get(&symbol.id) {
            for parent_id in parents {
                if let Some(parent) = graph.symbol(parent_id) {
                    if modified_ids.contains(&parent.id) {
                        continue;
                    }
                    if seen_callers.insert(parent.id.clone()) {
                        direct_callers.push(parent.clone());
                    }
                }
            }
        }
    }

    let mut queue = VecDeque::new();
    for symbol in modified {
        queue.push_back((symbol.id.clone(), 0usize));
    }
    let mut visited = modified_ids.clone();
    while let Some((current, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        if let Some(parents) = callers_index.get(&current) {
            for parent_id in parents {
                if !visited.insert(parent_id.clone()) {
                    continue;
                }
                if let Some(parent) = graph.symbol(parent_id) {
                    if parent.kind == SymbolKind::Test {
                        related_tests.push(parent.clone());
                    } else if !modified_ids.contains(&parent.id) {
                        transitive_callers.push(parent.clone());
                    }
                    queue.push_back((parent.id.clone(), depth + 1));
                }
            }
        }
    }

    let mut dependencies = Vec::new();
    let mut seen_deps = HashSet::new();
    for symbol in modified {
        if let Some(children) = callees_index.get(&symbol.id) {
            for child_id in children {
                if seen_deps.insert(child_id.clone()) {
                    if let Some(child) = graph.symbol(child_id) {
                        dependencies.push(child.clone());
                    }
                }
            }
        }
    }

    for symbol in modified {
        if symbol.kind == SymbolKind::Test && !related_tests.iter().any(|test| test.id == symbol.id)
        {
            related_tests.push(symbol.clone());
        }
    }
    related_tests.sort_by(|a, b| a.file.cmp(&b.file).then(a.name.cmp(&b.name)));
    related_tests.dedup_by(|a, b| a.id == b.id);
    direct_callers.sort_by(|a, b| a.file.cmp(&b.file).then(a.name.cmp(&b.name)));
    transitive_callers.retain(|symbol| {
        !direct_callers.iter().any(|direct| direct.id == symbol.id)
            && symbol.kind != SymbolKind::Test
    });
    transitive_callers.sort_by(|a, b| a.id.cmp(&b.id));
    transitive_callers.dedup_by(|a, b| a.id == b.id);

    let mut modules: Vec<String> = modified
        .iter()
        .chain(direct_callers.iter())
        .chain(transitive_callers.iter())
        .chain(related_tests.iter())
        .map(|symbol| module_of(&symbol.file))
        .collect();
    modules.sort();
    modules.dedup();

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut node_ids = HashSet::new();
    let push_node = |symbol: &Symbol,
                     role: &str,
                     nodes: &mut Vec<ImpactNode>,
                     node_ids: &mut HashSet<String>| {
        if node_ids.insert(symbol.id.clone()) {
            nodes.push(ImpactNode {
                id: symbol.id.clone(),
                name: symbol.name.clone(),
                kind: symbol.kind,
                file: symbol.file.clone(),
                start_line: symbol.start_line,
                role: role.to_string(),
            });
        }
    };

    for symbol in modified {
        push_node(symbol, "modified", &mut nodes, &mut node_ids);
    }
    for symbol in &direct_callers {
        push_node(symbol, "direct_caller", &mut nodes, &mut node_ids);
    }
    for symbol in &transitive_callers {
        push_node(symbol, "transitive_caller", &mut nodes, &mut node_ids);
    }
    for symbol in &related_tests {
        push_node(symbol, "test", &mut nodes, &mut node_ids);
    }
    for symbol in &dependencies {
        push_node(symbol, "dependency", &mut nodes, &mut node_ids);
    }

    for edge in &graph.edges {
        if node_ids.contains(&edge.caller) && node_ids.contains(&edge.callee) {
            edges.push(ImpactEdge {
                from: edge.caller.clone(),
                to: edge.callee.clone(),
            });
        }
    }

    let selected_tests = related_tests
        .iter()
        .map(|test| SelectedTest {
            id: test.id.clone(),
            name: test.name.clone(),
            file: test.file.clone(),
            command_hint: test_command_hint(test),
        })
        .collect();

    let mut paths = Vec::new();
    for test in &related_tests {
        for symbol in modified {
            if let Some(ids) = shortest_path(graph, &test.id, &symbol.id) {
                paths.push(ImpactPath {
                    from: test.name.clone(),
                    to: symbol.name.clone(),
                    symbols: ids
                        .iter()
                        .filter_map(|id| graph.symbol(id).map(|item| item.name.clone()))
                        .collect(),
                });
            }
        }
    }

    Ok(ImpactReport {
        modified: modified.to_vec(),
        direct_callers,
        transitive_callers,
        dependencies,
        related_tests,
        affected_modules: modules,
        nodes,
        edges,
        selected_tests,
        paths,
    })
}

pub fn path_for_test(impact: &ImpactReport, test_name: &str) -> Vec<String> {
    impact
        .paths
        .iter()
        .find(|path| path.from == test_name)
        .map(|path| path.symbols.clone())
        .unwrap_or_else(|| vec![test_name.to_string()])
}

pub fn representative_path(impact: &ImpactReport) -> Vec<String> {
    impact
        .paths
        .first()
        .map(|path| path.symbols.clone())
        .or_else(|| {
            impact
                .modified
                .first()
                .map(|symbol| vec![symbol.name.clone()])
        })
        .unwrap_or_default()
}

fn shortest_path(graph: &CodeGraph, start: &str, goal: &str) -> Option<Vec<String>> {
    let mut forward: HashMap<String, Vec<String>> = HashMap::new();
    for edge in &graph.edges {
        forward
            .entry(edge.caller.clone())
            .or_default()
            .push(edge.callee.clone());
    }
    let mut queue = VecDeque::from([start.to_string()]);
    let mut prev: HashMap<String, String> = HashMap::new();
    let mut seen = HashSet::from([start.to_string()]);
    while let Some(current) = queue.pop_front() {
        if current == goal {
            let mut path = vec![current.clone()];
            let mut cursor = current;
            while let Some(parent) = prev.get(&cursor) {
                path.push(parent.clone());
                cursor = parent.clone();
            }
            path.reverse();
            return Some(path);
        }
        if let Some(next) = forward.get(&current) {
            for neighbor in next {
                if seen.insert(neighbor.clone()) {
                    prev.insert(neighbor.clone(), current.clone());
                    queue.push_back(neighbor.clone());
                }
            }
        }
    }
    None
}

fn reverse_index(graph: &CodeGraph) -> HashMap<String, Vec<String>> {
    let mut index: HashMap<String, Vec<String>> = HashMap::new();
    for edge in &graph.edges {
        index
            .entry(edge.callee.clone())
            .or_default()
            .push(edge.caller.clone());
    }
    index
}

fn forward_index(graph: &CodeGraph) -> HashMap<String, Vec<String>> {
    let mut index: HashMap<String, Vec<String>> = HashMap::new();
    for edge in &graph.edges {
        index
            .entry(edge.caller.clone())
            .or_default()
            .push(edge.callee.clone());
    }
    index
}

fn module_of(file: &str) -> String {
    file.rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_else(|| ".".to_string())
}

fn test_command_hint(test: &Symbol) -> String {
    if test.file.ends_with(".py") {
        format!("python3 -m pytest {}::{} -q", test.file, test.name)
    } else {
        format!("npm test -- {}", test.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphreview_graph::{index_repository, SymbolKind};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn finds_transitive_callers_and_tests() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::create_dir_all(dir.path().join("tests")).unwrap();
        fs::write(
            dir.path().join("src/pricing.py"),
            "def calculate_price(amount):\n    return amount\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/orders.py"),
            "from src.pricing import calculate_price\n\ndef create_order(amount):\n    return calculate_price(amount)\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/invoice.py"),
            "from src.orders import create_order\n\ndef generate_invoice(amount):\n    return create_order(amount)\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("tests/test_invoice.py"),
            "from src.invoice import generate_invoice\n\ndef test_invoice_rounding():\n    assert generate_invoice(1) == 1\n",
        )
        .unwrap();

        let graph = index_repository(dir.path()).unwrap();
        let modified: Vec<_> = graph
            .symbols
            .iter()
            .filter(|symbol| symbol.name == "calculate_price")
            .cloned()
            .collect();
        let report = analyze_impact(&graph, &modified, 6).unwrap();
        assert!(report
            .direct_callers
            .iter()
            .any(|s| s.name == "create_order"));
        assert!(report
            .transitive_callers
            .iter()
            .any(|s| s.name == "generate_invoice"));
        assert!(report
            .related_tests
            .iter()
            .any(|s| s.name == "test_invoice_rounding" && s.kind == SymbolKind::Test));
        let path = path_for_test(&report, "test_invoice_rounding");
        assert_eq!(
            path,
            vec![
                "test_invoice_rounding".to_string(),
                "generate_invoice".to_string(),
                "create_order".to_string(),
                "calculate_price".to_string()
            ]
        );
    }
}
