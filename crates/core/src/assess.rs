use anyhow::Result;
use graphreview_adapter_orca::dispatch_review_shards;
use graphreview_git_diff::{git, git_root};
use graphreview_graph::{index_repository, indexed_files};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitRecord {
    pub sha: String,
    pub timestamp: i64,
    pub subject: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitLink {
    pub current_file: String,
    pub past_commits: Vec<String>,
    pub subjects: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityFinding {
    pub file: String,
    pub line: u32,
    pub rule: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssessReport {
    pub repo: String,
    pub head: String,
    pub commits_examined: usize,
    pub links: Vec<CommitLink>,
    pub reliability: ScoreCard,
    pub value: ScoreCard,
    pub outlook: Outlook,
    pub security: Vec<SecurityFinding>,
    pub concurrent_jobs: Vec<String>,
    pub mode: String,
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreCard {
    pub score: u32,
    pub label: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Outlook {
    pub survival: String,
    pub horizon_days: u32,
    pub goals: Vec<String>,
    pub reasons: Vec<String>,
}

pub fn run_assess(repo: &Path, limit: usize) -> Result<AssessReport> {
    let root = git_root(repo)?;
    let head = git(&root, &["rev-parse", "HEAD"])?.trim().to_string();
    let commits = load_history(&root, limit)?;
    let current_files = current_change_files(&root, &commits);
    let dispatch = dispatch_review_shards(
        "GraphReview project assess",
        &[
            "Link current files to earlier commits".into(),
            "Scan the tree for security findings".into(),
            "Index the code graph for value scoring".into(),
        ],
    )
    .unwrap_or(graphreview_adapter_orca::OrcaDispatch {
        mode: "local-concurrent".into(),
        commands: vec!["orca dispatch failed; local concurrent assess".into()],
        run_id: None,
    });

    let history_job = {
        let commits = commits.clone();
        let current_files = current_files.clone();
        thread::spawn(move || link_history(&current_files, &commits))
    };
    let security_job = {
        let root = root.clone();
        thread::spawn(move || scan_security(&root))
    };
    let graph_job = {
        let root = root.clone();
        thread::spawn(move || {
            let files = indexed_files(&root).unwrap_or_default();
            let graph = index_repository(&root).ok();
            (
                files.len(),
                graph.map(|item| item.symbols.len()).unwrap_or(0),
            )
        })
    };

    let links = history_job.join().unwrap_or_default();
    let security = security_job.join().unwrap_or_else(|_| Ok(Vec::new()))?;
    let (file_count, symbol_count) = graph_job.join().unwrap_or((0, 0));

    let reliability = score_reliability(&commits, &security);
    let value = score_value(&commits, file_count, symbol_count);
    let outlook = forecast(&commits, &reliability, &value, security.len());

    let report = AssessReport {
        repo: root.display().to_string(),
        head,
        commits_examined: commits.len(),
        links,
        reliability,
        value,
        outlook,
        security,
        concurrent_jobs: vec![
            "history-link".into(),
            "security-scan".into(),
            "graph-index".into(),
        ],
        mode: if dispatch.mode == "orca" {
            "orca+local".into()
        } else {
            "local-concurrent".into()
        },
        commands: dispatch.commands,
    };
    write_assess(&report, &root.join(".graphreview"))?;
    Ok(report)
}

fn load_history(repo: &Path, limit: usize) -> Result<Vec<CommitRecord>> {
    let raw = git(
        repo,
        &[
            "log",
            &format!("-n{limit}"),
            "--pretty=format:%H|%ct|%s",
            "--name-only",
        ],
    )?;
    let mut commits = Vec::new();
    let mut current: Option<CommitRecord> = None;
    for line in raw.lines() {
        if line.contains('|') && line.len() > 40 {
            if let Some(commit) = current.take() {
                commits.push(commit);
            }
            let mut parts = line.splitn(3, '|');
            let sha = parts.next().unwrap_or_default().to_string();
            let timestamp = parts.next().unwrap_or("0").parse().unwrap_or(0);
            let subject = parts.next().unwrap_or_default().to_string();
            current = Some(CommitRecord {
                sha,
                timestamp,
                subject,
                files: Vec::new(),
            });
        } else if !line.trim().is_empty() {
            if let Some(commit) = current.as_mut() {
                commit.files.push(line.trim().to_string());
            }
        }
    }
    if let Some(commit) = current {
        commits.push(commit);
    }
    Ok(commits)
}

fn current_change_files(repo: &Path, commits: &[CommitRecord]) -> Vec<String> {
    if let Some(head) = commits.first() {
        if !head.files.is_empty() {
            let mut files = head.files.clone();
            files.sort();
            files.dedup();
            return files;
        }
    }
    git(repo, &["diff", "--name-only", "HEAD~1", "HEAD"])
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn link_history(current_files: &[String], commits: &[CommitRecord]) -> Vec<CommitLink> {
    let mut links = Vec::new();
    for file in current_files {
        let mut past_commits = Vec::new();
        let mut subjects = Vec::new();
        for commit in commits.iter().skip(1) {
            if commit.files.iter().any(|item| item == file) {
                past_commits.push(commit.sha.chars().take(8).collect());
                subjects.push(commit.subject.clone());
            }
        }
        links.push(CommitLink {
            current_file: file.clone(),
            past_commits,
            subjects,
        });
    }
    links.sort_by(|a, b| a.current_file.cmp(&b.current_file));
    links
}

fn score_reliability(commits: &[CommitRecord], security: &[SecurityFinding]) -> ScoreCard {
    let mut score: i32 = 70;
    let mut reasons = Vec::new();
    let reverts = commits
        .iter()
        .filter(|commit| commit.subject.to_lowercase().contains("revert"))
        .count();
    if reverts > 0 {
        score -= 15;
        reasons.push(format!("历史里有 {reverts} 个 revert，变更稳定性要打折。"));
    } else {
        reasons.push("近期历史没有 revert。".into());
    }
    let test_commits = commits
        .iter()
        .filter(|commit| commit.files.iter().any(|file| file.contains("test")))
        .count();
    if test_commits * 2 >= commits.len().max(1) {
        score += 10;
        reasons.push("多数提交同时改到测试。".into());
    } else {
        score -= 10;
        reasons.push("测试没有跟上代码变化。".into());
    }
    if !security.is_empty() {
        score -= (security.len() as i32 * 8).min(30);
        reasons.push(format!("安全扫描发现 {} 个问题。", security.len()));
    } else {
        reasons.push("当前树没有命中内置安全规则。".into());
    }
    ScoreCard {
        score: score.clamp(0, 100) as u32,
        label: if score >= 70 {
            "可靠".into()
        } else if score >= 45 {
            "需观察".into()
        } else {
            "不可靠".into()
        },
        reasons,
    }
}

fn score_value(commits: &[CommitRecord], file_count: usize, symbol_count: usize) -> ScoreCard {
    let mut score: i32 = 50;
    let mut reasons = Vec::new();
    let avg_files = if commits.is_empty() {
        0.0
    } else {
        commits
            .iter()
            .map(|commit| commit.files.len())
            .sum::<usize>() as f64
            / commits.len() as f64
    };
    if avg_files > 0.0 && avg_files <= 6.0 {
        score += 15;
        reasons.push("提交范围比较集中。".into());
    } else if avg_files > 12.0 {
        score -= 10;
        reasons.push("单次提交改动面过大。".into());
    }
    if symbol_count > 0 && file_count > 0 {
        score += 10;
        reasons.push(format!(
            "代码图里有 {symbol_count} 个符号、{file_count} 个源文件。"
        ));
    }
    let feature_like = commits
        .iter()
        .filter(|commit| {
            let subject = commit.subject.to_lowercase();
            subject.contains("feat") || subject.contains("add") || subject.contains("fix")
        })
        .count();
    if feature_like > 0 {
        score += 10;
        reasons.push("近期提交能看出明确的功能或修复目标。".into());
    }
    ScoreCard {
        score: score.clamp(0, 100) as u32,
        label: if score >= 70 {
            "价值足够".into()
        } else if score >= 45 {
            "价值一般".into()
        } else {
            "价值不足".into()
        },
        reasons,
    }
}

fn forecast(
    commits: &[CommitRecord],
    reliability: &ScoreCard,
    value: &ScoreCard,
    security_count: usize,
) -> Outlook {
    let now = commits.first().map(|commit| commit.timestamp).unwrap_or(0);
    let oldest = commits.last().map(|commit| commit.timestamp).unwrap_or(now);
    let span_days = ((now - oldest).max(0) / 86400) as u32;
    let recent = commits
        .iter()
        .filter(|commit| now - commit.timestamp <= 30 * 86400)
        .count();
    let mut goals = BTreeSet::new();
    for commit in commits.iter().take(12) {
        let subject = commit.subject.to_lowercase();
        if subject.contains("security") || subject.contains("安全") {
            goals.insert("继续收敛安全问题".into());
        }
        if subject.contains("test") || subject.contains("测试") {
            goals.insert("补齐回归测试".into());
        }
        if subject.contains("fix") || subject.contains("修复") {
            goals.insert("稳定现有行为".into());
        }
        if subject.contains("feat") || subject.contains("add") {
            goals.insert("交付已开始的功能".into());
        }
    }
    if goals.is_empty() {
        goals.insert("保持可审查、可验证的小步变更".into());
    }
    let (survival, horizon_days) = if recent >= 4 && reliability.score >= 60 && security_count == 0
    {
        ("存活周期偏长", 180)
    } else if recent >= 1 && value.score >= 45 {
        ("仍在演进，需要持续验证", 90)
    } else {
        ("活跃度不足，存活周期偏短", 30)
    };
    Outlook {
        survival: survival.into(),
        horizon_days,
        goals: goals.into_iter().collect(),
        reasons: vec![
            format!("观察窗口约 {span_days} 天，近 30 天有 {recent} 个提交。"),
            format!(
                "可靠性 {}，价值 {}，安全问题 {} 个。",
                reliability.label, value.label, security_count
            ),
            "这是根据提交节奏、测试伴随和安全扫描做的预判，不是对项目寿命的保证。".into(),
        ],
    }
}

fn scan_security(root: &Path) -> Result<Vec<SecurityFinding>> {
    let findings = Arc::new(Mutex::new(Vec::new()));
    let paths = Arc::new(Mutex::new(collect_source_files(root)?));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let paths = Arc::clone(&paths);
        let findings = Arc::clone(&findings);
        let root = root.to_path_buf();
        handles.push(thread::spawn(move || loop {
            let next = paths.lock().unwrap().pop();
            let Some(path) = next else { break };
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
            for (index, line) in source.lines().enumerate() {
                for finding in line_findings(ext, line) {
                    findings.lock().unwrap().push(SecurityFinding {
                        file: relative.clone(),
                        line: index as u32 + 1,
                        rule: finding.0.into(),
                        detail: finding.1.into(),
                    });
                }
            }
        }));
    }
    for handle in handles {
        let _ = handle.join();
    }
    let mut findings = findings.lock().unwrap().clone();
    findings.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then(a.line.cmp(&b.line))
            .then(a.rule.cmp(&b.rule))
    });
    Ok(findings)
}

fn line_findings(ext: &str, line: &str) -> Vec<(&'static str, &'static str)> {
    let lower = line.to_lowercase();
    let mut findings = Vec::new();
    let dynamic = matches!(ext, "py" | "js" | "ts");
    if dynamic && has_call(&lower, "eval") {
        findings.push(("eval", "动态执行输入，存在注入风险"));
    }
    if dynamic && has_call(&lower, "exec") {
        findings.push(("exec", "动态执行代码，存在注入风险"));
    }
    if ext == "py" && lower.contains("pickle.loads") {
        findings.push(("pickle", "反序列化不可信数据"));
    }
    if ext == "py" && lower.contains("shell=true") {
        findings.push(("shell", "通过 shell 执行外部命令"));
    }
    if matches!(ext, "py" | "js" | "ts") && lower.contains("verify=false") {
        findings.push(("tls", "关闭了 TLS 校验"));
    }
    if quoted_assignment(&lower, "api_key") || quoted_assignment(&lower, "apikey") {
        findings.push(("secret", "代码里出现疑似密钥赋值"));
    }
    if quoted_assignment(&lower, "password") {
        findings.push(("secret", "代码里出现疑似口令赋值"));
    }
    findings
}

fn has_call(line: &str, name: &str) -> bool {
    let needle = format!("{name}(");
    let mut start = 0;
    while let Some(offset) = line[start..].find(&needle) {
        let index = start + offset;
        let boundary = index == 0
            || !line[..index]
                .chars()
                .last()
                .map(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                .unwrap_or(false);
        if boundary {
            return true;
        }
        start = index + needle.len();
    }
    false
}

fn quoted_assignment(line: &str, name: &str) -> bool {
    let Some(index) = line.find(name) else {
        return false;
    };
    let rest = line[index + name.len()..].trim_start();
    let Some(rest) = rest.strip_prefix('=').or_else(|| rest.strip_prefix(':')) else {
        return false;
    };
    let value = rest.trim_start();
    value.starts_with('"') || value.starts_with('\'')
}

fn collect_source_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in WalkDir::new(root).into_iter().filter_entry(|entry| {
        let name = entry.file_name().to_string_lossy();
        !matches!(
            name.as_ref(),
            ".git" | "target" | "node_modules" | ".graphreview" | ".venv" | "venv"
        )
    }) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("py" | "ts" | "js" | "rs" | "go")
        ) {
            files.push(path.to_path_buf());
        }
    }
    files.sort();
    Ok(files)
}

pub fn render_assess_markdown(report: &AssessReport) -> String {
    let mut out = String::new();
    out.push_str("# 项目评估\n\n");
    out.push_str(&format!(
        "仓库 `{}`  \nHEAD `{}`  \n检查提交数：{}\n\n",
        report.repo, report.head, report.commits_examined
    ));
    out.push_str(&format!("## 并发任务\n\n模式：`{}`\n\n", report.mode));
    for job in &report.concurrent_jobs {
        out.push_str(&format!("- `{job}`\n"));
    }
    out.push_str("\n## 过去与现在的提交关联\n\n");
    for link in &report.links {
        out.push_str(&format!(
            "- `{}` ← {}\n",
            link.current_file,
            if link.past_commits.is_empty() {
                "没有更早的同文件提交".into()
            } else {
                link.past_commits.join(", ")
            }
        ));
    }
    out.push_str(&format!(
        "\n## 可靠性\n\n**{}**（{}）\n\n",
        report.reliability.label, report.reliability.score
    ));
    for reason in &report.reliability.reasons {
        out.push_str(&format!("- {reason}\n"));
    }
    out.push_str(&format!(
        "\n## 价值\n\n**{}**（{}）\n\n",
        report.value.label, report.value.score
    ));
    for reason in &report.value.reasons {
        out.push_str(&format!("- {reason}\n"));
    }
    out.push_str(&format!(
        "\n## 存活与目标\n\n**{}**，观察地平线 {} 天。\n\n",
        report.outlook.survival, report.outlook.horizon_days
    ));
    for goal in &report.outlook.goals {
        out.push_str(&format!("- 目标：{goal}\n"));
    }
    for reason in &report.outlook.reasons {
        out.push_str(&format!("- {reason}\n"));
    }
    out.push_str("\n## 安全检测\n\n");
    if report.security.is_empty() {
        out.push_str("没有命中内置安全规则。\n");
    } else {
        for finding in &report.security {
            out.push_str(&format!(
                "- `{}:{}` {}：{}\n",
                finding.file, finding.line, finding.rule, finding.detail
            ));
        }
    }
    out
}

fn write_assess(report: &AssessReport, output_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(output_dir)?;
    std::fs::write(
        output_dir.join("assess.json"),
        serde_json::to_vec_pretty(report)?,
    )?;
    std::fs::write(output_dir.join("assess.md"), render_assess_markdown(report))?;
    Ok(())
}
