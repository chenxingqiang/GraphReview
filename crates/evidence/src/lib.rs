mod html;

use anyhow::Result;
use graphreview_formal::{FormalReport, FormalStatus};
use graphreview_git_diff::DiffReport;
use graphreview_impact::{path_for_test, representative_path, ImpactReport};
use graphreview_review::{Finding, ReviewResult};
use graphreview_sandbox::{TestDelta, VerificationReport};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

pub use html::render_html;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardMetrics {
    pub changed_files: usize,
    pub modified_functions: usize,
    pub potentially_affected_functions: usize,
    pub selected_tests: usize,
    pub passed: usize,
    pub failed: usize,
    pub candidate_findings: usize,
    pub verified_regressions: usize,
    pub formal_checks: usize,
    pub formal_counterexamples: usize,
    pub formal_proved: usize,
    pub review_time_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub finding_id: String,
    pub title: String,
    pub file: String,
    pub line: u32,
    pub impact_path: Vec<String>,
    pub tests: Vec<EvidenceTest>,
    pub conclusion: String,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceTest {
    pub name: String,
    pub base: String,
    pub head: String,
    pub delta: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewReport {
    pub product: String,
    pub base: String,
    pub head: String,
    pub metrics: DashboardMetrics,
    pub diff: DiffReport,
    pub impact: ImpactReport,
    pub review: ReviewResult,
    pub verification: VerificationReport,
    pub formal: FormalReport,
    pub evidence: Vec<EvidenceItem>,
}

pub fn build_report(
    diff: DiffReport,
    impact: ImpactReport,
    mut review: ReviewResult,
    verification: VerificationReport,
    formal: FormalReport,
    elapsed: Duration,
) -> ReviewReport {
    let regressions: Vec<_> = verification
        .tests
        .iter()
        .filter(|test| test.delta == TestDelta::CandidateRegression)
        .collect();

    if !regressions.is_empty() {
        let start = review.findings.len();
        for (offset, test) in regressions.iter().enumerate() {
            let modified = impact.modified.first();
            let file = modified
                .map(|symbol| symbol.file.clone())
                .unwrap_or_else(|| test.file.clone());
            let line = modified.map(|symbol| symbol.start_line).unwrap_or(1);
            let mut path = path_for_test(&impact, &test.name);
            if path.len() <= 1 {
                path = representative_path(&impact);
                if path.first().map(String::as_str) != Some(test.name.as_str()) {
                    path.insert(0, test.name.clone());
                }
            }
            review.findings.push(Finding {
                id: format!("GR-{:03}", start + offset + 1),
                title: format!("{} failed after the change", test.name),
                severity: "high".into(),
                file,
                line,
                summary: format!(
                    "Test `{}` passed on base and failed on head. This is a verified candidate regression.",
                    test.name
                ),
                source: "verification".into(),
                impact_path: path,
                verified: true,
            });
        }
    }

    for finding in &mut review.findings {
        if regressions
            .iter()
            .any(|test| finding.impact_path.contains(&test.name) || finding.file == test.file)
        {
            finding.verified = finding.verified
                || regressions
                    .iter()
                    .any(|test| test.delta == TestDelta::CandidateRegression);
        }
    }

    let formal_hits: Vec<_> = formal
        .checks
        .iter()
        .filter(|check| check.status == FormalStatus::Counterexample)
        .cloned()
        .collect();
    if !formal_hits.is_empty() {
        let start = review.findings.len();
        for (offset, check) in formal_hits.iter().enumerate() {
            let line = diff
                .symbols
                .iter()
                .find(|symbol| symbol.name == check.function && symbol.file == check.file)
                .map(|symbol| symbol.start_line)
                .unwrap_or(1);
            let mut path = representative_path(&impact);
            if path.last().map(String::as_str) != Some(check.function.as_str()) {
                path.push(check.function.clone());
            }
            let cex = check
                .counterexample
                .as_ref()
                .map(|item| {
                    let inputs = item
                        .inputs
                        .iter()
                        .map(|(key, value)| format!("{key}={value}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        " Counterexample: {inputs}; base={}; head={}.",
                        item.base_output.as_deref().unwrap_or("-"),
                        item.head_output.as_deref().unwrap_or("-")
                    )
                })
                .unwrap_or_default();
            review.findings.push(Finding {
                id: format!("GR-{:03}", start + offset + 1),
                title: format!(
                    "{} failed formal property {}",
                    check.function, check.property
                ),
                severity: "high".into(),
                file: check.file.clone(),
                line,
                summary: format!("{}{}", check.detail, cex),
                source: "formal".into(),
                impact_path: path,
                verified: true,
            });
        }
    }

    let evidence = review
        .findings
        .iter()
        .map(|finding| {
            let tests = verification
                .tests
                .iter()
                .map(|test| EvidenceTest {
                    name: test.name.clone(),
                    base: format!("{:?}", test.base).to_lowercase(),
                    head: format!("{:?}", test.head).to_lowercase(),
                    delta: delta_label(test.delta).to_string(),
                })
                .collect();
            let conclusion = if finding.source == "formal" {
                finding.summary.clone()
            } else if finding.verified {
                "Verification found a base-pass/head-fail test on the impacted path.".to_string()
            } else {
                finding.summary.clone()
            };
            EvidenceItem {
                finding_id: finding.id.clone(),
                title: finding.title.clone(),
                file: finding.file.clone(),
                line: finding.line,
                impact_path: finding.impact_path.clone(),
                tests,
                conclusion,
                verified: finding.verified,
            }
        })
        .collect::<Vec<_>>();

    let verified_regressions = regressions.len();
    let metrics = DashboardMetrics {
        changed_files: diff.files.len(),
        modified_functions: diff.symbols.len(),
        potentially_affected_functions: impact.direct_callers.len()
            + impact.transitive_callers.len()
            + impact.modified.len(),
        selected_tests: impact.selected_tests.len(),
        passed: verification.passed,
        failed: verification.failed,
        candidate_findings: review.findings.len(),
        verified_regressions,
        formal_checks: formal.checks.len(),
        formal_counterexamples: formal.counterexamples,
        formal_proved: formal.proved,
        review_time_ms: elapsed.as_millis(),
    };

    ReviewReport {
        product: "GraphReview".into(),
        base: diff.base.clone(),
        head: diff.head.clone(),
        metrics,
        diff,
        impact,
        review,
        verification,
        formal,
        evidence,
    }
}

pub fn write_reports(report: &ReviewReport, output_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(output_dir)?;
    std::fs::write(
        output_dir.join("report.json"),
        serde_json::to_vec_pretty(report)?,
    )?;
    std::fs::write(output_dir.join("report.md"), render_markdown(report))?;
    std::fs::write(output_dir.join("report.html"), render_html(report)?)?;
    Ok(())
}

fn delta_label(delta: TestDelta) -> &'static str {
    match delta {
        TestDelta::Pass => "pass",
        TestDelta::CandidateRegression => "candidate_regression",
        TestDelta::Preexisting => "preexisting",
        TestDelta::CandidateFix => "candidate_fix",
    }
}

pub fn render_markdown(report: &ReviewReport) -> String {
    let mut out = String::new();
    out.push_str("# GraphReview report\n\n");
    out.push_str(&format!(
        "Base `{}` → head `{}`\n\n",
        report.base, report.head
    ));
    out.push_str("| Metric | Result |\n|---|---:|\n");
    out.push_str(&format!(
        "| Changed files | {} |\n",
        report.metrics.changed_files
    ));
    out.push_str(&format!(
        "| Modified functions | {} |\n",
        report.metrics.modified_functions
    ));
    out.push_str(&format!(
        "| Potentially affected functions | {} |\n",
        report.metrics.potentially_affected_functions
    ));
    out.push_str(&format!(
        "| Selected tests | {} |\n",
        report.metrics.selected_tests
    ));
    out.push_str(&format!("| Passed | {} |\n", report.metrics.passed));
    out.push_str(&format!("| Failed | {} |\n", report.metrics.failed));
    out.push_str(&format!(
        "| Candidate findings | {} |\n",
        report.metrics.candidate_findings
    ));
    out.push_str(&format!(
        "| Verified regressions | {} |\n",
        report.metrics.verified_regressions
    ));
    out.push_str(&format!(
        "| Formal checks | {} |\n",
        report.metrics.formal_checks
    ));
    out.push_str(&format!(
        "| Formal counterexamples | {} |\n",
        report.metrics.formal_counterexamples
    ));
    out.push_str(&format!(
        "| Formal proved | {} |\n",
        report.metrics.formal_proved
    ));
    out.push_str(&format!(
        "| Review time | {} ms |\n\n",
        report.metrics.review_time_ms
    ));

    if !report.formal.checks.is_empty() {
        out.push_str("## Formal verification\n\n");
        out.push_str(&format!("Solver: `{}`\n\n", report.formal.solver));
        out.push_str("| Check | Function | Property | Status | Detail |\n|---|---|---|---|---|\n");
        for check in &report.formal.checks {
            out.push_str(&format!(
                "| {} | `{}` | {} | {:?} | {} |\n",
                check.id, check.function, check.property, check.status, check.detail
            ));
        }
        out.push('\n');
    }

    for item in &report.evidence {
        let mark = if item.verified {
            "VERIFIED"
        } else {
            "CANDIDATE"
        };
        out.push_str(&format!(
            "## {} · {} · {}\n\n",
            item.finding_id, mark, item.title
        ));
        out.push_str(&format!(
            "**Change location**\n\n`{}:{}`\n\n",
            item.file, item.line
        ));
        out.push_str(&format!(
            "**Impact path**\n\n`{}`\n\n",
            item.impact_path.join(" → ")
        ));
        if !item.tests.is_empty() {
            out.push_str("| Test | Base | Head | Delta |\n|---|---|---|---|\n");
            for test in &item.tests {
                out.push_str(&format!(
                    "| `{}` | {} | {} | {} |\n",
                    test.name, test.base, test.head, test.delta
                ));
            }
            out.push('\n');
        }
        out.push_str(&format!("**Conclusion**\n\n{}\n\n", item.conclusion));
    }
    out
}
