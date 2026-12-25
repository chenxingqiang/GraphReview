use crate::Finding;
use graphreview_git_diff::DiffReport;
use graphreview_impact::ImpactReport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LineComment {
    pub path: String,
    pub content: String,
    pub start_line: u32,
    pub end_line: u32,
    #[serde(default)]
    pub existing_code: Option<String>,
    #[serde(default)]
    pub suggestion_code: Option<String>,
}

pub fn impact_files(diff: &DiffReport, impact: &ImpactReport) -> Vec<String> {
    let mut files = BTreeSet::new();
    for file in &diff.files {
        files.insert(file.path.clone());
    }
    for symbol in impact
        .modified
        .iter()
        .chain(impact.direct_callers.iter())
        .chain(impact.transitive_callers.iter())
        .chain(impact.related_tests.iter())
    {
        files.insert(symbol.file.clone());
    }
    files.into_iter().collect()
}

pub fn scope_findings(findings: &[Finding], allowed: &[String]) -> Vec<Finding> {
    let allowed: BTreeSet<&str> = allowed.iter().map(String::as_str).collect();
    let mut scoped: Vec<Finding> = findings
        .iter()
        .filter(|finding| allowed.contains(finding.file.as_str()))
        .cloned()
        .collect();
    scoped.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then(a.line.cmp(&b.line))
            .then(a.id.cmp(&b.id))
    });
    scoped
}

pub fn findings_to_comments(findings: &[Finding]) -> Vec<LineComment> {
    findings
        .iter()
        .map(|finding| LineComment {
            path: finding.file.clone(),
            content: finding.summary.clone(),
            start_line: finding.line,
            end_line: finding.line,
            existing_code: None,
            suggestion_code: None,
        })
        .collect()
}

pub fn write_ocr_rule(path: &std::path::Path, allowed: &[String]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let includes: Vec<String> = allowed.iter().map(|file| format!("\"{file}\"")).collect();
    let body = format!(
        "{{\n  \"includes\": [{}],\n  \"excludes\": []\n}}\n",
        includes.join(", ")
    );
    std::fs::write(path, body)?;
    Ok(())
}
