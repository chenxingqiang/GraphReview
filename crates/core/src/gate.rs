use crate::pipeline::PipelineOptions;
use crate::rsi::{load_active_policy, record_outcome, Outcome};
use anyhow::{Context, Result};
use graphreview_git_diff::{analyze_patch, git_root};
use graphreview_graph::indexed_files;
use graphreview_impact::ImpactReport;
use graphreview_review::{
    findings_to_comments, impact_files, review_concurrent, scope_findings, write_ocr_background,
    write_ocr_rule, LineComment,
};
use graphreview_sandbox::{run_repo_tests, RepoTestRun, TestOutcome};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeRecommendation {
    Pass,
    NeedsChanges,
    Reject,
}

impl MergeRecommendation {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "通过",
            Self::NeedsChanges => "要改",
            Self::Reject => "因测试失败退回",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateAudit {
    pub files_read: usize,
    pub files: Vec<String>,
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateReport {
    pub repo: String,
    pub base: String,
    pub head: String,
    pub recommendation: MergeRecommendation,
    pub recommendation_label: String,
    pub impact: ImpactReport,
    pub comments: Vec<LineComment>,
    pub review_mode: String,
    pub review_shards: usize,
    pub policy_id: String,
    pub max_depth: usize,
    pub tests: GateTests,
    pub audit: GateAudit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateTests {
    pub sandbox: String,
    pub selected: Vec<graphreview_sandbox::ComparedTest>,
    pub repo_test: Option<RepoTestRun>,
    pub failed: bool,
}

#[derive(Debug, Clone)]
pub struct GateInput {
    pub repo: PathBuf,
    pub base: Option<String>,
    pub head: Option<String>,
    pub diff_file: Option<PathBuf>,
}

pub fn run_gate(input: &GateInput) -> Result<GateReport> {
    let root = git_root(&input.repo)?;
    let mut commands = vec![format!(
        "git -C {} rev-parse --show-toplevel",
        root.display()
    )];

    let diff = if let Some(diff_file) = &input.diff_file {
        commands.push(format!("read {}", diff_file.display()));
        let patch = std::fs::read_to_string(diff_file)
            .with_context(|| format!("failed to read diff {}", diff_file.display()))?;
        analyze_patch(&root, &patch)?
    } else {
        let base = input.base.clone().unwrap_or_else(|| "main".into());
        let head = input.head.clone().unwrap_or_else(|| "HEAD".into());
        commands.push(format!("git diff {base}...{head}"));
        let mut options = PipelineOptions::new(&root, &base);
        options.head = head;
        crate::pipeline::run_diff(&options)?
    };

    let files = indexed_files(&root)?;
    commands.push(format!("index {} source files", files.len()));
    let graph = graphreview_graph::index_repository(&root)?;
    let modified = graphreview_git_diff::map_changed_symbols_to_graph(&diff, &graph)
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    let policy = load_active_policy(&root);
    let mut impact = graphreview_impact::analyze_impact(&graph, &modified, policy.max_depth)?;
    sort_impact(&mut impact);

    let output_dir = root.join(".graphreview");
    std::fs::create_dir_all(&output_dir)?;
    let background = output_dir.join("ocr-background.md");
    write_ocr_background(&background, &impact)?;
    let allowed = impact_files(&diff, &impact);
    let rule = output_dir.join("ocr-rule.json");
    write_ocr_rule(&rule, &allowed)?;

    let concurrent = review_concurrent(&diff, &graph, &impact, 4);
    commands.extend(concurrent.commands.clone());
    let scoped = scope_findings(&concurrent.result.findings, &allowed);
    let comments = findings_to_comments(&scoped);

    let mut selected_files: Vec<String> = impact
        .selected_tests
        .iter()
        .map(|test| test.file.clone())
        .collect();
    selected_files.sort();
    selected_files.dedup();

    let repo_test = match run_repo_tests(&root, &diff.head, &selected_files) {
        Ok(run) => {
            commands.push(run.command.clone());
            Some(run)
        }
        Err(err) => {
            commands.push(format!("repo tests skipped: {err}"));
            None
        }
    };

    let tests_failed = repo_test
        .as_ref()
        .map(|run| run.outcome != TestOutcome::Pass)
        .unwrap_or(false);

    let recommendation = if tests_failed {
        MergeRecommendation::Reject
    } else if comments.iter().any(|comment| !comment.content.is_empty())
        && scoped.iter().any(|finding| finding.severity != "low")
    {
        MergeRecommendation::NeedsChanges
    } else {
        MergeRecommendation::Pass
    };

    let report = GateReport {
        repo: root.display().to_string(),
        base: diff.base.clone(),
        head: diff.head.clone(),
        recommendation,
        recommendation_label: recommendation.label().to_string(),
        impact,
        comments,
        review_mode: concurrent.mode,
        review_shards: concurrent.shards.len(),
        policy_id: policy.id.clone(),
        max_depth: policy.max_depth,
        tests: GateTests {
            sandbox: repo_test
                .as_ref()
                .map(|run| run.sandbox.clone())
                .unwrap_or_else(|| "none".into()),
            selected: vec![],
            repo_test,
            failed: tests_failed,
        },
        audit: GateAudit {
            files_read: files.len(),
            files,
            commands,
        },
    };
    write_gate_report(&report, &output_dir)?;
    let issue_comments: Vec<(String, u32, String)> = report
        .comments
        .iter()
        .map(|comment| {
            (
                comment.path.clone(),
                comment.start_line,
                comment.content.clone(),
            )
        })
        .collect();
    crate::issues::publish_gate_issues(&root, &report.recommendation_label, &issue_comments)?;
    record_outcome(
        &root,
        &Outcome {
            head: report.head.clone(),
            policy_id: report.policy_id.clone(),
            max_depth: report.max_depth,
            selected_tests: report
                .impact
                .selected_tests
                .iter()
                .map(|test| test.name.clone())
                .collect(),
            recommendation: Some(report.recommendation_label.clone()),
        },
    )?;
    Ok(report)
}

fn sort_impact(impact: &mut ImpactReport) {
    impact
        .modified
        .sort_by(|a, b| a.file.cmp(&b.file).then(a.name.cmp(&b.name)));
    impact
        .direct_callers
        .sort_by(|a, b| a.file.cmp(&b.file).then(a.name.cmp(&b.name)));
    impact
        .transitive_callers
        .sort_by(|a, b| a.file.cmp(&b.file).then(a.name.cmp(&b.name)));
    impact
        .related_tests
        .sort_by(|a, b| a.file.cmp(&b.file).then(a.name.cmp(&b.name)));
}

pub fn render_gate_markdown(report: &GateReport) -> String {
    let mut out = String::new();
    out.push_str("# 衡审报告\n\n");
    out.push_str(&format!(
        "仓库 `{}`  \nBase `{}` → head `{}`\n\n",
        report.repo, report.base, report.head
    ));
    out.push_str("## 合并建议\n\n");
    out.push_str(&format!(
        "**{}** (`{}`)\n\n",
        report.recommendation_label,
        serde_json::to_string(&report.recommendation)
            .unwrap_or_default()
            .trim_matches('"')
    ));
    if report.tests.failed {
        out.push_str("测试失败，不建议合并。\n\n");
    }

    out.push_str("## 影响面\n\n");
    out.push_str("### 改动函数\n");
    for symbol in &report.impact.modified {
        out.push_str(&format!(
            "- `{}` ({}:{})\n",
            symbol.name, symbol.file, symbol.start_line
        ));
    }
    out.push_str("\n### 调用方\n");
    for symbol in report
        .impact
        .direct_callers
        .iter()
        .chain(report.impact.transitive_callers.iter())
    {
        out.push_str(&format!(
            "- `{}` ({}:{})\n",
            symbol.name, symbol.file, symbol.start_line
        ));
    }
    out.push_str("\n### 相关测试\n");
    for test in &report.impact.related_tests {
        out.push_str(&format!(
            "- `{}` ({}:{})\n",
            test.name, test.file, test.start_line
        ));
    }

    out.push_str("\n## 并发审查\n\n");
    out.push_str(&format!(
        "模式：`{}`  \n分片数：{}  \n策略：`{}`（深度 {}）\n",
        report.review_mode, report.review_shards, report.policy_id, report.max_depth
    ));

    out.push_str("\n## 审查意见\n\n");
    if report.comments.is_empty() {
        out.push_str("没有行级意见。\n");
    } else {
        for comment in &report.comments {
            out.push_str(&format!(
                "- `{}:{}` {}\n",
                comment.path, comment.start_line, comment.content
            ));
        }
    }

    out.push_str("\n## 测试结果\n\n");
    out.push_str(&format!("沙箱：`{}`\n\n", report.tests.sandbox));
    if let Some(repo_test) = &report.tests.repo_test {
        out.push_str(&format!(
            "- 仓库测试 `{}` → {:?}\n",
            repo_test.command, repo_test.outcome
        ));
    }
    for test in &report.tests.selected {
        out.push_str(&format!(
            "- `{}` base={:?} head={:?} ({:?})\n",
            test.name, test.base, test.head, test.delta
        ));
    }

    out.push_str("\n## 审计\n\n");
    out.push_str(&format!("读取文件数：{}\n\n", report.audit.files_read));
    out.push_str("执行命令：\n");
    for command in &report.audit.commands {
        out.push_str(&format!("- `{command}`\n"));
    }
    out
}

fn write_gate_report(report: &GateReport, output_dir: &Path) -> Result<()> {
    std::fs::write(
        output_dir.join("gate.json"),
        serde_json::to_vec_pretty(report)?,
    )?;
    std::fs::write(output_dir.join("gate.md"), render_gate_markdown(report))?;
    Ok(())
}
