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
        "{}",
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
fn gate_records_outcome_and_uses_promoted_policy() {
    let repo = setup_pricing_repo();
    let gate = graphreview()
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
        gate.status.success(),
        "{}",
        String::from_utf8_lossy(&gate.stderr)
    );
    let outcomes = fs::read_to_string(repo.path().join(".graphreview/rsi/outcomes.jsonl")).unwrap();
    assert!(outcomes.contains("\"policy_id\""), "{outcomes}");
    assert!(outcomes.contains("test_invoice_rounding"), "{outcomes}");

    let eval = graphreview()
        .args([
            "eval",
            "--repo",
            repo.path().to_str().unwrap(),
            "--base",
            "main",
            "--expected-test",
            "test_invoice_rounding",
            "--promote",
        ])
        .output()
        .unwrap();
    assert!(
        eval.status.success(),
        "{}",
        String::from_utf8_lossy(&eval.stderr)
    );
    let promotion: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/rsi/promotion.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(promotion["holdout_passed"], true);
    assert_eq!(promotion["promoted"], false);
    assert!(!repo.path().join(".graphreview/rsi/active.json").exists());

    fs::write(
        repo.path().join(".graphreview/rsi/active.json"),
        r#"{"id":"Z","description":"too shallow","max_depth":1}"#,
    )
    .unwrap();
    let promote = graphreview()
        .args([
            "eval",
            "--repo",
            repo.path().to_str().unwrap(),
            "--base",
            "main",
            "--expected-test",
            "test_invoice_rounding",
            "--promote",
        ])
        .output()
        .unwrap();
    assert!(
        promote.status.success(),
        "{}",
        String::from_utf8_lossy(&promote.stderr)
    );
    let promoted: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/rsi/promotion.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(promoted["promoted"], true);
    assert_eq!(promoted["previous"], "Z");
    let active: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/rsi/active.json")).unwrap(),
    )
    .unwrap();
    let policy_id = active["id"].as_str().unwrap().to_string();
    assert!(["A", "B", "C"].contains(&policy_id.as_str()), "{active}");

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
    let report: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/gate.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["policy_id"], policy_id);
    assert_eq!(report["max_depth"], active["max_depth"]);
    let selected: Vec<&str> = report["impact"]["selected_tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|test| test["name"].as_str().unwrap())
        .collect();
    assert!(selected.contains(&"test_invoice_rounding"), "{report}");
}

#[test]
fn eval_does_not_promote_when_holdout_misses_expected_test() {
    let repo = setup_pricing_repo();
    let eval = graphreview()
        .args([
            "eval",
            "--repo",
            repo.path().to_str().unwrap(),
            "--base",
            "main",
            "--expected-test",
            "test_that_does_not_exist",
            "--promote",
        ])
        .output()
        .unwrap();
    assert!(
        eval.status.success(),
        "{}",
        String::from_utf8_lossy(&eval.stderr)
    );
    let promotion: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/rsi/promotion.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(promotion["promoted"], false);
    assert_eq!(promotion["holdout_passed"], false);
    assert!(!repo.path().join(".graphreview/rsi/active.json").exists());
}
