use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_AUTHOR_NAME", "GraphReview")
        .env("GIT_AUTHOR_EMAIL", "graphreview@example.com")
        .env("GIT_COMMITTER_NAME", "GraphReview")
        .env("GIT_COMMITTER_EMAIL", "graphreview@example.com")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn setup_pricing_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/pricing");
    copy_dir(&fixture.join("base"), dir.path());
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "base pricing"]);
    git(dir.path(), &["checkout", "-b", "rounding-change"]);
    copy_dir(&fixture.join("head"), dir.path());
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "truncate cents"]);
    dir
}

fn graphreview() -> Command {
    Command::new(env!("CARGO_BIN_EXE_graphreview"))
}

#[test]
fn gate_rejects_failing_tests_and_stays_stable() {
    let repo = setup_pricing_repo();
    let first = graphreview()
        .args([
            "gate",
            "--repo",
            repo.path().to_str().unwrap(),
            "--base",
            "main",
            "--head",
            "HEAD",
        ])
        .output()
        .unwrap();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/gate.json")).unwrap(),
    )
    .unwrap();
    let modified: Vec<String> = report["impact"]["modified"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_string())
        .collect();
    assert!(modified.iter().any(|name| name == "calculate_price"));
    let comments = report["comments"].as_array().unwrap();
    assert!(!comments.is_empty());
    assert!(comments.iter().all(|comment| {
        comment["path"].as_str().unwrap().contains('.')
            && comment["start_line"].as_u64().unwrap() >= 1
    }));
    assert_eq!(report["recommendation"], "reject");
    assert_eq!(report["review_mode"], "local-concurrent");
    assert!(report["review_shards"].as_u64().unwrap() >= 1);
    assert_eq!(report["recommendation_label"], "因测试失败退回");
    let markdown = fs::read_to_string(repo.path().join(".graphreview/gate.md")).unwrap();
    assert!(markdown.contains("不建议合并"), "{markdown}");
    assert!(
        report["tests"]["repo_test"]["outcome"] == "fail" || report["tests"]["failed"] == true,
        "{report}"
    );
    assert!(markdown.contains("读取文件数"), "{markdown}");
    assert!(report["audit"]["files_read"].as_u64().unwrap() >= 1);
    assert!(!report["audit"]["commands"].as_array().unwrap().is_empty());

    let second = graphreview()
        .args([
            "gate",
            "--repo",
            repo.path().to_str().unwrap(),
            "--base",
            "main",
            "--head",
            "HEAD",
        ])
        .output()
        .unwrap();
    assert!(second.status.success());
    let again: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/gate.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["impact"]["modified"], again["impact"]["modified"]);
    assert_eq!(report["recommendation"], again["recommendation"]);
    assert_eq!(report["comments"], again["comments"]);
}

#[test]
fn gate_accepts_a_diff_file() {
    let repo = setup_pricing_repo();
    let diff = Command::new("git")
        .args(["diff", "main", "HEAD"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let diff_path = repo.path().join("change.diff");
    fs::write(&diff_path, diff.stdout).unwrap();
    let output = graphreview()
        .args([
            "gate",
            "--repo",
            repo.path().to_str().unwrap(),
            "--diff",
            diff_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/gate.json")).unwrap(),
    )
    .unwrap();
    let modified: Vec<&str> = report["impact"]["modified"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect();
    assert!(modified.contains(&"calculate_price"));
}
