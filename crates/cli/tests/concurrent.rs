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

#[test]
fn concurrent_gate_review_is_stable_and_records_shards() {
    let dir = TempDir::new().unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/pricing");
    copy_dir(&fixture.join("base"), dir.path());
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "base"]);
    git(dir.path(), &["checkout", "-b", "change"]);
    copy_dir(&fixture.join("head"), dir.path());
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "head"]);

    let bin = env!("CARGO_BIN_EXE_graphreview");
    let run = || {
        let output = Command::new(bin)
            .args([
                "gate",
                "--repo",
                dir.path().to_str().unwrap(),
                "--base",
                "main",
                "--head",
                "HEAD",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_str::<serde_json::Value>(
            &fs::read_to_string(dir.path().join(".graphreview/gate.json")).unwrap(),
        )
        .unwrap()
    };
    let first = run();
    let second = run();
    assert_eq!(first["review_mode"], "local-concurrent");
    assert_eq!(first["comments"], second["comments"]);
    assert_eq!(first["recommendation"], second["recommendation"]);
    let markdown = fs::read_to_string(dir.path().join(".graphreview/gate.md")).unwrap();
    assert!(markdown.contains("并发审查"), "{markdown}");
}
