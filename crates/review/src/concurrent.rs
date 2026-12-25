use crate::{heuristic_review_symbols, Finding, ReviewResult};
use graphreview_adapter_orca::dispatch_review_shards;
use graphreview_git_diff::{ChangedSymbol, DiffReport};
use graphreview_graph::CodeGraph;
use graphreview_impact::ImpactReport;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewShard {
    pub id: String,
    pub file: String,
    pub symbols: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConcurrentReview {
    pub mode: String,
    pub shards: Vec<ReviewShard>,
    pub commands: Vec<String>,
    pub result: ReviewResult,
}

pub fn split_shards(diff: &DiffReport) -> Vec<ReviewShard> {
    let mut files: Vec<String> = diff
        .symbols
        .iter()
        .map(|symbol| symbol.file.clone())
        .collect();
    files.sort();
    files.dedup();
    files
        .into_iter()
        .enumerate()
        .map(|(index, file)| {
            let mut symbols: Vec<String> = diff
                .symbols
                .iter()
                .filter(|symbol| symbol.file == file)
                .map(|symbol| symbol.name.clone())
                .collect();
            symbols.sort();
            symbols.dedup();
            ReviewShard {
                id: format!("shard-{:02}", index + 1),
                file,
                symbols,
            }
        })
        .collect()
}

pub fn review_concurrent(
    diff: &DiffReport,
    graph: &CodeGraph,
    impact: &ImpactReport,
    concurrency: usize,
) -> ConcurrentReview {
    let shards = split_shards(diff);
    let specs: Vec<String> = shards
        .iter()
        .map(|shard| {
            format!(
                "Review only {} symbols {:?} with impact context. Return line comments.",
                shard.file, shard.symbols
            )
        })
        .collect();
    let dispatch = dispatch_review_shards("GraphReview concurrent review", &specs).unwrap_or(
        graphreview_adapter_orca::OrcaDispatch {
            mode: "local-concurrent".into(),
            commands: vec!["orca dispatch failed; local concurrent review".into()],
            run_id: None,
        },
    );

    let findings = review_shards_locally(diff, graph, impact, &shards, concurrency.max(1));
    ConcurrentReview {
        mode: if dispatch.mode == "orca" {
            "orca+local".into()
        } else {
            "local-concurrent".into()
        },
        shards,
        commands: dispatch.commands,
        result: ReviewResult {
            engine: "concurrent".into(),
            findings,
            ocr_status: Some(format!("concurrent review mode {}", dispatch.mode)),
        },
    }
}

fn review_shards_locally(
    diff: &DiffReport,
    graph: &CodeGraph,
    impact: &ImpactReport,
    shards: &[ReviewShard],
    concurrency: usize,
) -> Vec<Finding> {
    let queue = Arc::new(Mutex::new(shards.to_vec()));
    let collected = Arc::new(Mutex::new(Vec::new()));
    let workers = concurrency.min(shards.len().max(1));
    let mut handles = Vec::new();
    for _ in 0..workers {
        let queue = Arc::clone(&queue);
        let collected = Arc::clone(&collected);
        let diff = diff.clone();
        let graph = graph.clone();
        let impact = impact.clone();
        handles.push(thread::spawn(move || loop {
            let shard = {
                let mut queue = queue.lock().unwrap();
                queue.pop()
            };
            let Some(shard) = shard else {
                break;
            };
            let symbols: Vec<ChangedSymbol> = diff
                .symbols
                .iter()
                .filter(|symbol| symbol.file == shard.file)
                .cloned()
                .collect();
            let mut findings = heuristic_review_symbols(&symbols, &impact, &graph);
            collected.lock().unwrap().append(&mut findings);
        }));
    }
    for handle in handles {
        let _ = handle.join();
    }
    let mut findings = collected.lock().unwrap().clone();
    findings.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then(a.line.cmp(&b.line))
            .then(a.title.cmp(&b.title))
    });
    for (index, finding) in findings.iter_mut().enumerate() {
        finding.id = format!("GR-{:03}", index + 1);
        finding.source = "concurrent".into();
    }
    findings
}
