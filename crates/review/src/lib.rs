mod concurrent;
mod gate;

pub use concurrent::{review_concurrent, split_shards, ConcurrentReview, ReviewShard};
pub use gate::{findings_to_comments, impact_files, scope_findings, write_ocr_rule, LineComment};

use anyhow::Result;
use graphreview_adapter_ocr::{ocr_available, run_ocr_review, OcrReview};
use graphreview_git_diff::DiffReport;
use graphreview_graph::CodeGraph;
use graphreview_impact::{representative_path, ImpactReport};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub title: String,
    pub severity: String,
    pub file: String,
    pub line: u32,
    pub summary: String,
    pub source: String,
    pub impact_path: Vec<String>,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewResult {
    pub engine: String,
    pub findings: Vec<Finding>,
    pub ocr_status: Option<String>,
}

pub fn review_change(
    repo: &Path,
    diff: &DiffReport,
    graph: &CodeGraph,
    impact: &ImpactReport,
    background_file: Option<&Path>,
) -> Result<ReviewResult> {
    if ocr_available() {
        match run_ocr_review(repo, &diff.base, &diff.head, background_file) {
            Ok(ocr) => {
                return Ok(from_ocr(ocr, graph, impact));
            }
            Err(err) => {
                let mut fallback = heuristic_review(diff, impact);
                fallback.ocr_status = Some(format!("ocr failed, used built-in reviewer: {err}"));
                return Ok(fallback);
            }
        }
    }
    Ok(heuristic_review(diff, impact))
}

fn from_ocr(ocr: OcrReview, graph: &CodeGraph, impact: &ImpactReport) -> ReviewResult {
    let mut findings = Vec::new();
    for (index, comment) in ocr.comments.iter().enumerate() {
        let line = comment.start_line.unwrap_or(1);
        let impact_path = {
            let path = impact_path_for(graph, impact, &comment.path, line);
            if path.is_empty() {
                representative_path(impact)
            } else {
                path
            }
        };
        findings.push(Finding {
            id: format!("GR-{:03}", index + 1),
            title: first_sentence(&comment.content),
            severity: "medium".into(),
            file: comment.path.clone(),
            line,
            summary: comment.content.clone(),
            source: "ocr".into(),
            impact_path,
            verified: false,
        });
    }
    ReviewResult {
        engine: "ocr".into(),
        findings,
        ocr_status: Some(ocr.status),
    }
}

fn heuristic_review(diff: &DiffReport, impact: &ImpactReport) -> ReviewResult {
    let graph = CodeGraph::default();
    let mut findings = heuristic_review_symbols(&diff.symbols, impact, &graph);
    findings.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    ReviewResult {
        engine: "builtin".into(),
        findings,
        ocr_status: Some("ocr CLI not available; used graph-based reviewer".into()),
    }
}

pub fn heuristic_review_symbols(
    symbols: &[graphreview_git_diff::ChangedSymbol],
    impact: &ImpactReport,
    graph: &CodeGraph,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (index, symbol) in symbols.iter().enumerate() {
        let related: Vec<String> = impact
            .related_tests
            .iter()
            .map(|test| test.name.clone())
            .collect();
        let mut path = representative_path(impact);
        if path.is_empty() {
            path.push(symbol.name.clone());
        }
        let title = if related.is_empty() {
            format!("{} changed without a covering test path", symbol.name)
        } else {
            format!("{} changed on a tested call path", symbol.name)
        };
        findings.push(Finding {
            id: format!("GR-{:03}", index + 1),
            title,
            severity: if related.is_empty() {
                "medium".into()
            } else {
                "low".into()
            },
            file: symbol.file.clone(),
            line: symbol.start_line,
            summary: format!(
                "{} `{}` in {}. Direct callers: {}. Related tests: {}.",
                match symbol.change {
                    graphreview_git_diff::SymbolChange::Added => "Added",
                    graphreview_git_diff::SymbolChange::Deleted => "Deleted",
                    graphreview_git_diff::SymbolChange::Modified => "Modified",
                },
                symbol.name,
                symbol.file,
                join_names(impact.direct_callers.iter().map(|s| s.name.as_str())),
                if related.is_empty() {
                    "none".into()
                } else {
                    related.join(", ")
                }
            ),
            source: "graph".into(),
            impact_path: path,
            verified: false,
        });
        let _ = graph;
    }
    findings
}

pub fn impact_path_for(
    graph: &CodeGraph,
    impact: &ImpactReport,
    file: &str,
    line: u32,
) -> Vec<String> {
    if graph.symbol_at(file, line).is_some() || !impact.modified.is_empty() {
        return representative_path(impact);
    }
    Vec::new()
}

fn first_sentence(text: &str) -> String {
    text.split(['.', '\n'])
        .next()
        .unwrap_or(text)
        .trim()
        .chars()
        .take(80)
        .collect()
}

fn join_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let collected: Vec<&str> = names.collect();
    if collected.is_empty() {
        "none".into()
    } else {
        collected.join(", ")
    }
}

pub fn write_ocr_background(path: &Path, impact: &ImpactReport) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut body = String::from("# GraphReview impact context\n\n");
    body.push_str("Use these call paths when judging the change. Prefer findings that sit on a tested path.\n\n");
    body.push_str("## Modified symbols\n");
    for symbol in &impact.modified {
        body.push_str(&format!(
            "- `{}` ({}:{})\n",
            symbol.name, symbol.file, symbol.start_line
        ));
    }
    body.push_str("\n## Direct callers\n");
    for symbol in &impact.direct_callers {
        body.push_str(&format!(
            "- `{}` ({}:{})\n",
            symbol.name, symbol.file, symbol.start_line
        ));
    }
    body.push_str("\n## Related tests\n");
    for test in &impact.related_tests {
        body.push_str(&format!(
            "- `{}` ({}:{})\n",
            test.name, test.file, test.start_line
        ));
    }
    std::fs::write(path, body)?;
    Ok(())
}
