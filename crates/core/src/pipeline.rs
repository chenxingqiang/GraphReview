use anyhow::{Context, Result};
use graphreview_adapter_spannercg::probe;
use graphreview_evidence::{build_report, write_reports, ReviewReport};
use graphreview_formal::{verify_formal, FormalReport};
use graphreview_git_diff::{analyze_diff, git_root, map_changed_symbols_to_graph, DiffReport};
use graphreview_graph::{index_repository, CodeGraph, GraphStore};
use graphreview_impact::{analyze_impact, ImpactReport};
use graphreview_review::{review_change, write_ocr_background};
use graphreview_sandbox::{verify_tests, VerificationReport};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct PipelineOptions {
    pub repo: PathBuf,
    pub base: String,
    pub head: String,
    pub max_depth: usize,
    pub skip_verify: bool,
}

impl PipelineOptions {
    pub fn new(repo: impl Into<PathBuf>, base: impl Into<String>) -> Self {
        Self {
            repo: repo.into(),
            base: base.into(),
            head: "HEAD".into(),
            max_depth: 0,
            skip_verify: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewBundle {
    pub diff: DiffReport,
    pub graph: CodeGraph,
    pub impact: ImpactReport,
    pub report: Option<ReviewReport>,
}

pub fn run_diff(options: &PipelineOptions) -> Result<DiffReport> {
    analyze_diff(&options.repo, &options.base, &options.head)
}

pub fn run_impact(options: &PipelineOptions) -> Result<(DiffReport, CodeGraph, ImpactReport)> {
    let diff = run_diff(options)?;
    let root = git_root(&options.repo)?;
    let graph = index_repository(&root)?;
    persist_graph(&root, &graph)?;
    let modified = map_changed_symbols_to_graph(&diff, &graph)
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    let depth = if options.max_depth == 0 {
        crate::rsi::load_active_policy(&root).max_depth
    } else {
        options.max_depth
    };
    let impact = analyze_impact(&graph, &modified, depth)?;
    Ok((diff, graph, impact))
}

pub fn run_verify(options: &PipelineOptions) -> Result<VerificationReport> {
    let (diff, _, impact) = run_impact(options)?;
    verify_tests(
        Path::new(&diff.repo_root),
        &diff.merge_base,
        &diff.head,
        &impact.selected_tests,
    )
}

pub fn run_formal(options: &PipelineOptions) -> Result<FormalReport> {
    let diff = run_diff(options)?;
    verify_formal(Path::new(&diff.repo_root), &diff)
}

pub fn run_review(options: &PipelineOptions) -> Result<ReviewReport> {
    let started = Instant::now();
    let (diff, graph, impact) = run_impact(options)?;
    let root = PathBuf::from(&diff.repo_root);
    let output_dir = root.join(".graphreview");
    std::fs::create_dir_all(&output_dir)?;
    let background = output_dir.join("ocr-background.md");
    write_ocr_background(&background, &impact)?;

    let review = review_change(&root, &diff, &graph, &impact, Some(&background))?;
    let verification = if options.skip_verify {
        VerificationReport {
            sandbox: "skipped".into(),
            tests: vec![],
            passed: 0,
            failed: 0,
            commands: vec![],
            repo_test: None,
        }
    } else {
        verify_tests(&root, &diff.merge_base, &diff.head, &impact.selected_tests)?
    };
    let formal = verify_formal(&root, &diff)?;
    let report = build_report(
        diff,
        impact,
        review,
        verification,
        formal,
        started.elapsed(),
    );
    write_reports(&report, &output_dir)?;
    crate::issues::publish_review_issues(&root, &report)?;
    let policy = crate::rsi::load_active_policy(&root);
    crate::rsi::record_outcome(
        &root,
        &crate::rsi::Outcome {
            head: report.diff.head.clone(),
            policy_id: policy.id,
            max_depth: policy.max_depth,
            selected_tests: report
                .impact
                .selected_tests
                .iter()
                .map(|test| test.name.clone())
                .collect(),
            recommendation: None,
        },
    )?;
    let backend = probe()?;
    std::fs::write(
        output_dir.join("backend.json"),
        serde_json::to_vec_pretty(&backend)?,
    )?;
    Ok(report)
}

fn persist_graph(root: &Path, graph: &CodeGraph) -> Result<()> {
    let store = GraphStore::open(&root.join(".graphreview").join("graph.sqlite"))
        .context("failed to open graph store")?;
    store.save(graph)?;
    Ok(())
}
