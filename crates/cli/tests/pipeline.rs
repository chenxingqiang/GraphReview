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

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/pricing")
}

fn setup_pricing_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    copy_dir(&fixture_root().join("base"), dir.path());
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "base pricing"]);
    git(dir.path(), &["checkout", "-b", "rounding-change"]);
    copy_dir(&fixture_root().join("head"), dir.path());
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "truncate cents"]);
    dir
}

fn graphreview() -> Command {
    Command::new(env!("CARGO_BIN_EXE_graphreview"))
}

#[test]
fn diff_detects_modified_calculate_price() {
    let repo = setup_pricing_repo();
    let output = graphreview()
        .args([
            "diff",
            "--base",
            "main",
            "--repo",
            repo.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("calculate_price"), "{stdout}");
    assert!(stdout.contains("src/pricing.py"), "{stdout}");
}

#[test]
fn impact_selects_invoice_and_checkout_tests() {
    let repo = setup_pricing_repo();
    let output = graphreview()
        .args([
            "impact",
            "--base",
            "main",
            "--repo",
            repo.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("test_invoice_rounding"), "{stdout}");
    assert!(stdout.contains("generate_invoice"), "{stdout}");
    assert!(stdout.contains("create_order"), "{stdout}");
    let impact: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let paths = impact["paths"].as_array().unwrap();
    assert!(paths.iter().any(|path| {
        path["symbols"]
            == serde_json::json!([
                "test_invoice_rounding",
                "generate_invoice",
                "create_order",
                "calculate_price"
            ])
    }));
}

#[test]
fn review_verifies_rounding_regression() {
    let repo = setup_pricing_repo();
    let output = graphreview()
        .args([
            "review",
            "--base",
            "main",
            "--repo",
            repo.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = repo.path().join(".graphreview/report.json");
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(report_path).unwrap()).unwrap();
    assert!(
        report["metrics"]["verified_regressions"].as_u64().unwrap() >= 1,
        "{report}"
    );
    let tests = report["verification"]["tests"].as_array().unwrap();
    assert!(tests.iter().any(|test| {
        test["name"] == "test_invoice_rounding"
            && test["base"] == "pass"
            && test["head"] == "fail"
            && test["delta"] == "candidate_regression"
    }));
    assert!(repo.path().join(".graphreview/report.html").exists());
    assert!(repo.path().join(".graphreview/report.md").exists());
    assert!(
        report["metrics"]["formal_counterexamples"]
            .as_u64()
            .unwrap()
            >= 1,
        "{report}"
    );
    let formal = report["formal"]["checks"].as_array().unwrap();
    assert!(formal.iter().any(|check| {
        check["property"] == "equivalent_to_base" && check["status"] == "counterexample"
    }));
}

#[test]
fn formal_command_finds_rounding_counterexample() {
    let repo = setup_pricing_repo();
    let output = graphreview()
        .args([
            "formal",
            "--base",
            "main",
            "--repo",
            repo.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("equivalent_to_base"), "{stdout}");
    assert!(stdout.contains("counterexample"), "{stdout}");
    assert!(stdout.contains("18.17"), "{stdout}");
    assert!(stdout.contains("19.99"), "{stdout}");
    assert!(stdout.contains("19.98"), "{stdout}");
}
