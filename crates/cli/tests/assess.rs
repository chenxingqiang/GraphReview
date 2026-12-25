use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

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

#[test]
fn assess_links_history_and_reports_security() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("src/pricing.py"),
        "def calculate_price(amount):\n    return amount\n",
    )
    .unwrap();
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "add pricing"]);

    fs::write(
        dir.path().join("src/pricing.py"),
        "def calculate_price(amount):\n    return round(amount, 2)\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("tests")).unwrap();
    fs::write(
        dir.path().join("tests/test_pricing.py"),
        "def test_price():\n    assert True\n",
    )
    .unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "fix pricing and add test"]);

    fs::write(
        dir.path().join("src/unsafe.py"),
        "def load(user):\n    return eval(user)\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/eval.rs"),
        "pub fn eval(value: i32) -> i32 {\n    value\n}\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/pricing.py"),
        "def calculate_price(amount):\n    return round(amount, 2) + 0\n",
    )
    .unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "change pricing again"]);

    let bin = env!("CARGO_BIN_EXE_graphreview");
    let run = || {
        let output = Command::new(bin)
            .args(["assess", "--repo", dir.path().to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_str::<serde_json::Value>(
            &fs::read_to_string(dir.path().join(".graphreview/assess.json")).unwrap(),
        )
        .unwrap()
    };

    let first = run();
    let links = first["links"].as_array().unwrap();
    assert!(links.iter().any(|link| {
        link["current_file"] == "src/pricing.py"
            && link["past_commits"].as_array().unwrap().len() >= 1
    }));
    let security = first["security"].as_array().unwrap();
    assert!(security.iter().any(|finding| {
        finding["file"] == "src/unsafe.py" && finding["rule"] == "eval" && finding["line"] == 2
    }));
    assert!(!security
        .iter()
        .any(|finding| finding["file"] == "src/eval.rs"));
    assert_eq!(first["mode"], "local-concurrent");
    assert!(first["reliability"]["score"].as_u64().is_some());
    assert!(first["value"]["score"].as_u64().is_some());
    assert!(first["outlook"]["survival"].as_str().unwrap().len() > 0);
    let markdown = fs::read_to_string(dir.path().join(".graphreview/assess.md")).unwrap();
    assert!(markdown.contains("过去与现在的提交关联"), "{markdown}");
    assert!(markdown.contains("安全检测"), "{markdown}");

    let second = run();
    assert_eq!(first["links"], second["links"]);
    assert_eq!(first["security"], second["security"]);
    assert_eq!(
        first["reliability"]["score"],
        second["reliability"]["score"]
    );
}
