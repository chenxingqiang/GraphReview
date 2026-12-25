use std::fs;
use std::os::unix::fs::PermissionsExt;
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
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/example/pricing.git",
        ],
    );
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "base pricing"]);
    git(dir.path(), &["checkout", "-b", "rounding-change"]);
    copy_dir(&fixture.join("head"), dir.path());
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "truncate cents"]);
    dir
}

fn fake_gh(dir: &Path) -> PathBuf {
    let bin = dir.join("gh");
    let log = dir.join("gh.log");
    let script = format!(
        r#"#!/bin/sh
echo "$@" >> "{log}"
if [ "$1" = "issue" ] && [ "$2" = "list" ]; then
  if [ -f "{dir}/issues.json" ]; then
    cat "{dir}/issues.json"
  else
    echo '[]'
  fi
  exit 0
fi
if [ "$1" = "issue" ] && [ "$2" = "create" ]; then
  title=""
  body=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --title) title="$2"; shift 2 ;;
      --body) body="$2"; shift 2 ;;
      *) shift ;;
    esac
  done
  python3 - "$title" "$body" "{dir}/issues.json" <<'PY'
import json, sys
from pathlib import Path
title, body, path = sys.argv[1], sys.argv[2], Path(sys.argv[3])
issues = json.loads(path.read_text()) if path.exists() else []
number = len(issues) + 1
issues.append({{
    "number": number,
    "title": title,
    "body": body,
    "url": f"https://github.com/example/pricing/issues/{{number}}",
}})
path.write_text(json.dumps(issues))
print(f"https://github.com/example/pricing/issues/{{number}}")
PY
  exit 0
fi
echo "unexpected gh $*" >&2
exit 1
"#,
        log = log.display(),
        dir = dir.display()
    );
    fs::write(&bin, script).unwrap();
    let mut perms = fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&bin, perms).unwrap();
    bin
}

#[test]
fn review_creates_github_issues_with_gh_and_skips_duplicates() {
    let repo = setup_pricing_repo();
    let tools = TempDir::new().unwrap();
    let gh = fake_gh(tools.path());
    let bin = env!("CARGO_BIN_EXE_graphreview");

    let first = Command::new(bin)
        .args([
            "review",
            "--base",
            "main",
            "--repo",
            repo.path().to_str().unwrap(),
        ])
        .env("GRAPHREVIEW_GH_BIN", &gh)
        .output()
        .unwrap();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );

    let issues: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/issues.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(issues["repo"], "example/pricing");
    let created = issues["created"].as_array().unwrap();
    assert!(!created.is_empty(), "{issues}");
    assert!(created.iter().any(|item| {
        item["url"]
            .as_str()
            .unwrap()
            .starts_with("https://github.com/example/pricing/issues/")
            && item["title"]
                .as_str()
                .unwrap()
                .contains("test_invoice_rounding")
    }));

    let log = fs::read_to_string(tools.path().join("gh.log")).unwrap();
    assert!(log.contains("issue create"), "{log}");
    assert!(log.contains("--repo example/pricing"), "{log}");

    let second = Command::new(bin)
        .args([
            "review",
            "--base",
            "main",
            "--repo",
            repo.path().to_str().unwrap(),
        ])
        .env("GRAPHREVIEW_GH_BIN", &gh)
        .output()
        .unwrap();
    assert!(second.status.success());
    let again: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/issues.json")).unwrap(),
    )
    .unwrap();
    assert!(again["created"].as_array().unwrap().is_empty(), "{again}");
    assert!(!again["skipped"].as_array().unwrap().is_empty(), "{again}");
}

#[test]
fn review_without_github_remote_does_not_call_gh() {
    let repo = setup_pricing_repo();
    git(repo.path(), &["remote", "remove", "origin"]);
    let tools = TempDir::new().unwrap();
    let gh = fake_gh(tools.path());
    let output = Command::new(env!("CARGO_BIN_EXE_graphreview"))
        .args([
            "review",
            "--base",
            "main",
            "--repo",
            repo.path().to_str().unwrap(),
        ])
        .env("GRAPHREVIEW_GH_BIN", &gh)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!tools.path().join("gh.log").exists());
    let issues: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.path().join(".graphreview/issues.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(issues["status"], "skipped");
}
