use anyhow::{anyhow, Context, Result};
use graphreview_evidence::ReviewReport;
use graphreview_git_diff::git;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssueRecord {
    pub fingerprint: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssuePublish {
    pub status: String,
    pub repo: Option<String>,
    pub created: Vec<IssueRecord>,
    pub skipped: Vec<IssueRecord>,
    pub detail: String,
}

#[derive(Debug, Clone)]
struct IssueDraft {
    fingerprint: String,
    title: String,
    body: String,
}

pub fn publish_review_issues(repo: &Path, report: &ReviewReport) -> Result<IssuePublish> {
    let drafts = report
        .review
        .findings
        .iter()
        .filter(|finding| finding.verified || finding.severity != "low")
        .map(|finding| IssueDraft {
            fingerprint: format!("{}:{}:{}", finding.file, finding.line, finding.title),
            title: format!(
                "[GraphReview] {}:{} {}",
                finding.file, finding.line, finding.title
            ),
            body: format!(
                "GraphReview 自动提交。\n\n- 文件：`{}:{}`\n- 严重级别：{}\n- 来源：{}\n- 影响路径：{}\n\n{}\n\n<!-- graphreview:{} -->\n",
                finding.file,
                finding.line,
                finding.severity,
                finding.source,
                if finding.impact_path.is_empty() {
                    "无".into()
                } else {
                    finding.impact_path.join(" → ")
                },
                finding.summary,
                format!("{}:{}:{}", finding.file, finding.line, finding.title)
            ),
        })
        .collect::<Vec<_>>();
    publish(repo, drafts)
}

pub fn publish_gate_issues(
    repo: &Path,
    recommendation: &str,
    comments: &[(String, u32, String)],
) -> Result<IssuePublish> {
    if recommendation == "通过" {
        let result = IssuePublish {
            status: "skipped".into(),
            repo: github_repo(repo).ok(),
            created: vec![],
            skipped: vec![],
            detail: "gate passed; no issue created".into(),
        };
        write_publish(repo, &result)?;
        return Ok(result);
    }
    let drafts = comments
        .iter()
        .map(|(path, line, content)| IssueDraft {
            fingerprint: format!("{path}:{line}:{content}"),
            title: format!("[GraphReview] {path}:{line}"),
            body: format!(
                "GraphReview 合并关自动提交。\n\n- 建议：{recommendation}\n- 位置：`{path}:{line}`\n\n{content}\n\n<!-- graphreview:{path}:{line}:{content} -->\n"
            ),
        })
        .collect::<Vec<_>>();
    publish(repo, drafts)
}

fn publish(repo: &Path, drafts: Vec<IssueDraft>) -> Result<IssuePublish> {
    let github = match github_repo(repo) {
        Ok(value) => value,
        Err(err) => {
            let result = IssuePublish {
                status: "skipped".into(),
                repo: None,
                created: vec![],
                skipped: vec![],
                detail: err.to_string(),
            };
            write_publish(repo, &result)?;
            return Ok(result);
        }
    };
    let Some(gh) = gh_bin() else {
        let result = IssuePublish {
            status: "skipped".into(),
            repo: Some(github),
            created: vec![],
            skipped: vec![],
            detail: "gh CLI is not available".into(),
        };
        write_publish(repo, &result)?;
        return Ok(result);
    };

    let existing = list_open_issues(&gh, &github)?;
    let mut created = Vec::new();
    let mut skipped = Vec::new();
    for draft in drafts {
        if let Some(found) = existing.iter().find(|issue| {
            issue.title.contains(&draft.fingerprint) || issue.body.contains(&draft.fingerprint)
        }) {
            skipped.push(IssueRecord {
                fingerprint: draft.fingerprint,
                title: draft.title,
                url: found.url.clone(),
            });
            continue;
        }
        let url = create_issue(&gh, &github, &draft)?;
        created.push(IssueRecord {
            fingerprint: draft.fingerprint,
            title: draft.title,
            url,
        });
    }
    let result = IssuePublish {
        status: "published".into(),
        repo: Some(github),
        created,
        skipped,
        detail: "issues published with gh".into(),
    };
    write_publish(repo, &result)?;
    Ok(result)
}

#[derive(Debug, Deserialize)]
struct GhIssue {
    title: String,
    url: String,
    #[serde(default)]
    body: String,
}

fn list_open_issues(gh: &str, repo: &str) -> Result<Vec<GhIssue>> {
    let output = Command::new(gh)
        .args([
            "issue",
            "list",
            "--repo",
            repo,
            "--state",
            "open",
            "--limit",
            "100",
            "--json",
            "title,url,body",
        ])
        .output()
        .context("failed to list GitHub issues")?;
    if !output.status.success() {
        return Err(anyhow!(
            "gh issue list failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(stdout.trim()).context("failed to parse gh issue list")
}

fn create_issue(gh: &str, repo: &str, draft: &IssueDraft) -> Result<String> {
    let output = Command::new(gh)
        .args([
            "issue",
            "create",
            "--repo",
            repo,
            "--title",
            &draft.title,
            "--body",
            &draft.body,
        ])
        .output()
        .context("failed to create GitHub issue")?;
    if !output.status.success() {
        return Err(anyhow!(
            "gh issue create failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn github_repo(repo: &Path) -> Result<String> {
    let remote = git(repo, &["remote", "get-url", "origin"])?;
    parse_github_remote(remote.trim()).ok_or_else(|| anyhow!("origin is not a GitHub remote"))
}

fn parse_github_remote(remote: &str) -> Option<String> {
    let trimmed = remote.trim().trim_end_matches(".git");
    let marker = "github.com/";
    let index = trimmed
        .find(marker)
        .or_else(|| trimmed.find("github.com:"))?;
    let rest = if trimmed[index..].starts_with(marker) {
        &trimmed[index + marker.len()..]
    } else {
        &trimmed[index + "github.com:".len()..]
    };
    let rest = rest.trim_start_matches('/');
    if rest.split('/').count() >= 2 && !rest.contains('@') {
        Some(rest.to_string())
    } else {
        None
    }
}

fn gh_bin() -> Option<String> {
    if let Ok(explicit) = std::env::var("GRAPHREVIEW_GH_BIN") {
        return Some(explicit);
    }
    Command::new("gh")
        .arg("--version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|_| "gh".into())
}

fn write_publish(repo: &Path, publish: &IssuePublish) -> Result<()> {
    let dir = repo.join(".graphreview");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("issues.json"), serde_json::to_vec_pretty(publish)?)?;
    Ok(())
}
