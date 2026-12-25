use anyhow::{anyhow, Result};
use graphreview_adapter_srt::{run_command, srt_available, write_settings, SandboxSettings};
use graphreview_impact::SelectedTest;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    Pass,
    Fail,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestDelta {
    Pass,
    CandidateRegression,
    Preexisting,
    CandidateFix,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRun {
    pub name: String,
    pub file: String,
    pub outcome: TestOutcome,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComparedTest {
    pub name: String,
    pub file: String,
    pub base: TestOutcome,
    pub head: TestOutcome,
    pub delta: TestDelta,
    pub base_output: String,
    pub head_output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationReport {
    pub sandbox: String,
    pub tests: Vec<ComparedTest>,
    pub passed: usize,
    pub failed: usize,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub repo_test: Option<RepoTestRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoTestRun {
    pub command: String,
    pub outcome: TestOutcome,
    pub stdout: String,
    pub stderr: String,
    pub sandbox: String,
}

pub fn verify_tests(
    repo: &Path,
    merge_base: &str,
    head: &str,
    tests: &[SelectedTest],
) -> Result<VerificationReport> {
    if tests.is_empty() {
        return Ok(VerificationReport {
            sandbox: sandbox_label(),
            tests: vec![],
            passed: 0,
            failed: 0,
            commands: vec![],
            repo_test: None,
        });
    }

    let work = tempfile::tempdir()?;
    let base_dir = work.path().join("base");
    let head_dir = work.path().join("head");
    add_worktree(repo, &base_dir, merge_base)?;
    add_worktree(repo, &head_dir, head)?;

    let settings_path = work.path().join("sandbox.json");
    write_settings(&settings_path, &SandboxSettings::default())?;

    let mut compared = Vec::new();
    let mut sandbox_used = sandbox_label();
    for test in tests {
        let base_run = run_one(&base_dir, test, Some(&settings_path))?;
        let head_run = run_one(&head_dir, test, Some(&settings_path))?;
        sandbox_used = if srt_available() {
            "srt".into()
        } else {
            "local-restricted".into()
        };
        compared.push(ComparedTest {
            name: test.name.clone(),
            file: test.file.clone(),
            delta: classify(base_run.outcome, head_run.outcome),
            base: base_run.outcome,
            head: head_run.outcome,
            base_output: trim_output(&base_run.stdout, &base_run.stderr),
            head_output: trim_output(&head_run.stdout, &head_run.stderr),
        });
    }

    let _ = remove_worktree(repo, &base_dir);
    let _ = remove_worktree(repo, &head_dir);

    let passed = compared
        .iter()
        .filter(|test| test.head == TestOutcome::Pass)
        .count();
    let failed = compared
        .iter()
        .filter(|test| {
            test.head == TestOutcome::Fail || test.delta == TestDelta::CandidateRegression
        })
        .count();

    Ok(VerificationReport {
        sandbox: sandbox_used,
        tests: compared,
        passed,
        failed,
        commands: vec![],
        repo_test: None,
    })
}

pub fn detect_repo_test_command(repo: &Path) -> Option<(String, Vec<String>)> {
    if repo.join("pytest.ini").exists()
        || repo.join("pyproject.toml").exists()
        || repo.join("tests").is_dir()
    {
        return Some((
            "python3".into(),
            vec!["-m".into(), "pytest".into(), "-q".into()],
        ));
    }
    if repo.join("package.json").exists() {
        return Some(("npm".into(), vec!["test".into()]));
    }
    if repo.join("Cargo.toml").exists() {
        return Some(("cargo".into(), vec!["test".into(), "--offline".into()]));
    }
    None
}

pub fn run_repo_tests(repo: &Path, head: &str, test_files: &[String]) -> Result<RepoTestRun> {
    let work = tempfile::tempdir()?;
    let head_dir = work.path().join("head");
    add_worktree(repo, &head_dir, head)?;
    let settings_path = work.path().join("sandbox.json");
    write_settings(&settings_path, &SandboxSettings::default())?;

    let (program, mut args) = detect_repo_test_command(&head_dir)
        .ok_or_else(|| anyhow!("no repository test command detected"))?;
    if program == "python3" && !test_files.is_empty() {
        let scoped: Vec<String> = test_files
            .iter()
            .filter(|file| file.starts_with("tests/") || file.contains("/tests/"))
            .filter(|file| !file.starts_with("examples/"))
            .cloned()
            .collect();
        if !scoped.is_empty() {
            args.extend(scoped);
        } else {
            args.push("tests".into());
        }
    }
    let command = format!("{program} {}", args.join(" "));
    let result = run_command(
        &head_dir,
        &program,
        &args,
        Some(&settings_path),
        Duration::from_secs(180),
    )?;
    let _ = remove_worktree(repo, &head_dir);
    let outcome = if result.status == 0 {
        TestOutcome::Pass
    } else if result.status == 124 {
        TestOutcome::Error
    } else {
        TestOutcome::Fail
    };
    Ok(RepoTestRun {
        command: if result.sandbox == "srt" {
            format!("srt --settings sandbox.json -- {command}")
        } else {
            command
        },
        outcome,
        stdout: trim_output(&result.stdout, &result.stderr),
        stderr: String::new(),
        sandbox: result.sandbox,
    })
}

pub fn classify(base: TestOutcome, head: TestOutcome) -> TestDelta {
    match (base, head) {
        (TestOutcome::Pass, TestOutcome::Pass) => TestDelta::Pass,
        (TestOutcome::Pass, TestOutcome::Fail) | (TestOutcome::Pass, TestOutcome::Error) => {
            TestDelta::CandidateRegression
        }
        (TestOutcome::Fail, TestOutcome::Pass) | (TestOutcome::Error, TestOutcome::Pass) => {
            TestDelta::CandidateFix
        }
        _ => TestDelta::Preexisting,
    }
}

fn run_one(cwd: &Path, test: &SelectedTest, settings: Option<&Path>) -> Result<TestRun> {
    let (program, args) = command_for(cwd, test)?;
    let result = run_command(cwd, &program, &args, settings, Duration::from_secs(60))?;
    let outcome = if result.status == 0 {
        TestOutcome::Pass
    } else if result.status == 124 {
        TestOutcome::Error
    } else {
        TestOutcome::Fail
    };
    Ok(TestRun {
        name: test.name.clone(),
        file: test.file.clone(),
        outcome,
        stdout: result.stdout,
        stderr: result.stderr,
        duration_ms: result.duration_ms,
    })
}

fn command_for(cwd: &Path, test: &SelectedTest) -> Result<(String, Vec<String>)> {
    if test.file.ends_with(".py") {
        if cwd.join("pytest.ini").exists() || cwd.join("pyproject.toml").exists() || which("pytest")
        {
            return Ok((
                "python3".into(),
                vec![
                    "-m".into(),
                    "pytest".into(),
                    format!("{}::{}", test.file, test.name),
                    "-q".into(),
                ],
            ));
        }
        return Ok((
            "python3".into(),
            vec![
                "-m".into(),
                "unittest".into(),
                format!(
                    "{}.{}",
                    test.file.trim_end_matches(".py").replace('/', "."),
                    test.name
                ),
            ],
        ));
    }
    if cwd.join("package.json").exists() {
        return Ok((
            "npm".into(),
            vec!["test".into(), "--".into(), test.file.clone()],
        ));
    }
    Err(anyhow!("no test runner detected for {}", test.file))
}

fn which(bin: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {bin}")])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn add_worktree(repo: &Path, dest: &Path, rev: &str) -> Result<()> {
    let output = Command::new("git")
        .args([
            "worktree",
            "add",
            "--detach",
            dest.to_str().unwrap_or_default(),
            rev,
        ])
        .current_dir(repo)
        .output()?;
    if !output.status.success() {
        return Err(anyhow!(
            "git worktree add failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

fn remove_worktree(repo: &Path, dest: &Path) -> Result<()> {
    let _ = Command::new("git")
        .args([
            "worktree",
            "remove",
            "--force",
            dest.to_str().unwrap_or_default(),
        ])
        .current_dir(repo)
        .output()?;
    Ok(())
}

fn sandbox_label() -> String {
    if srt_available() {
        "srt".into()
    } else {
        "local-restricted".into()
    }
}

fn trim_output(stdout: &str, stderr: &str) -> String {
    let mut text = String::new();
    text.push_str(stdout);
    if !stderr.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(stderr);
    }
    text.chars().take(4000).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_base_head_matrix() {
        assert_eq!(
            classify(TestOutcome::Pass, TestOutcome::Pass),
            TestDelta::Pass
        );
        assert_eq!(
            classify(TestOutcome::Pass, TestOutcome::Fail),
            TestDelta::CandidateRegression
        );
        assert_eq!(
            classify(TestOutcome::Fail, TestOutcome::Fail),
            TestDelta::Preexisting
        );
        assert_eq!(
            classify(TestOutcome::Fail, TestOutcome::Pass),
            TestDelta::CandidateFix
        );
    }
}
