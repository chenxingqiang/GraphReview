use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrComment {
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub start_line: Option<u32>,
    #[serde(default)]
    pub end_line: Option<u32>,
    #[serde(default)]
    pub existing_code: Option<String>,
    #[serde(default)]
    pub suggestion_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrReview {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub comments: Vec<OcrComment>,
    #[serde(default)]
    pub message: Option<String>,
}

pub fn ocr_available() -> bool {
    Command::new("ocr")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

pub fn run_ocr_review(
    repo: &Path,
    base: &str,
    head: &str,
    background_file: Option<&Path>,
) -> Result<OcrReview> {
    if !ocr_available() {
        return Err(anyhow!("ocr CLI is not installed"));
    }

    let mut command = Command::new("ocr");
    command.current_dir(repo).args([
        "review",
        "--from",
        base,
        "--to",
        head,
        "--format",
        "json",
        "--audience",
        "agent",
    ]);
    if let Some(path) = background_file {
        command.arg("--background-file").arg(path);
    }

    let output = command.output().context("failed to execute ocr review")?;
    if !output.status.success() {
        return Err(anyhow!(
            "ocr review failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).with_context(|| format!("failed to parse ocr JSON: {stdout}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ocr_json_comments() {
        let raw = r#"{
            "status": "success",
            "comments": [
                {
                    "path": "src/pricing.py",
                    "content": "Rounding order changed.",
                    "start_line": 2,
                    "end_line": 2
                }
            ]
        }"#;
        let parsed: OcrReview = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.comments.len(), 1);
        assert_eq!(parsed.comments[0].path, "src/pricing.py");
        assert_eq!(parsed.comments[0].start_line, Some(2));
    }
}
