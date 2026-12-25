use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrcaStatus {
    pub available: bool,
    pub binary: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrcaDispatch {
    pub mode: String,
    pub commands: Vec<String>,
    pub run_id: Option<String>,
}

pub fn probe() -> OrcaStatus {
    for binary in candidate_bins() {
        if let Ok(output) = Command::new(&binary).args(["status", "--json"]).output() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if output.status.success() && looks_like_orca(&stdout) {
                return OrcaStatus {
                    available: true,
                    binary: Some(binary),
                    detail: stdout.trim().to_string(),
                };
            }
        }
    }
    OrcaStatus {
        available: false,
        binary: None,
        detail: "Orca runtime is not running; concurrent review will use local workers.".into(),
    }
}

pub fn dispatch_review_shards(objective: &str, shards: &[String]) -> Result<OrcaDispatch> {
    let status = probe();
    let Some(binary) = status.binary else {
        return Ok(OrcaDispatch {
            mode: "local-concurrent".into(),
            commands: vec!["orca runtime unavailable; local concurrent review".into()],
            run_id: None,
        });
    };

    let mut commands = Vec::new();
    let run = run_json(
        &binary,
        &[
            "orchestration",
            "run-create",
            "--objective",
            objective,
            "--json",
        ],
    )?;
    commands.push(format!(
        "{binary} orchestration run-create --objective <review> --json"
    ));
    let run_id = run
        .pointer("/result/id")
        .or_else(|| run.pointer("/result/runId"))
        .or_else(|| run.get("id"))
        .and_then(|value| value.as_str())
        .map(str::to_string);

    for shard in shards {
        let created = run_json(
            &binary,
            &[
                "orchestration",
                "task-create",
                "--spec",
                shard,
                "--task-title",
                "graphreview-shard",
                "--json",
            ],
        )?;
        commands.push(format!(
            "{binary} orchestration task-create --task-title graphreview-shard --json"
        ));
        if let Some(task_id) = created
            .pointer("/result/id")
            .or_else(|| created.get("id"))
            .and_then(|value| value.as_str())
        {
            let started = Command::new(&binary)
                .args([
                    "orchestration",
                    "worker-start",
                    "--task",
                    task_id,
                    "--worktree",
                    "new-child",
                    "--agent",
                    "codex",
                    "--json",
                ])
                .output()?;
            commands.push(format!(
                "{binary} orchestration worker-start --task {task_id} --worktree new-child --agent codex --json"
            ));
            if !started.status.success() {
                return Ok(OrcaDispatch {
                    mode: "local-concurrent".into(),
                    commands,
                    run_id,
                });
            }
        }
    }

    Ok(OrcaDispatch {
        mode: "orca".into(),
        commands,
        run_id,
    })
}

fn candidate_bins() -> Vec<String> {
    let mut bins = Vec::new();
    if let Ok(explicit) = std::env::var("GRAPHREVIEW_ORCA_BIN") {
        bins.push(explicit);
    }
    bins.push("orca-ide".into());
    bins.push("orca".into());
    bins
}

fn looks_like_orca(stdout: &str) -> bool {
    let lower = stdout.to_lowercase();
    lower.contains("orca") || lower.contains("\"ok\"") || lower.contains("runtime")
}

fn run_json(binary: &str, args: &[&str]) -> Result<serde_json::Value> {
    let output = Command::new(binary).args(args).output()?;
    if !output.status.success() {
        return Err(anyhow!(
            "{binary} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(stdout.trim()).or_else(|_| {
        Ok(serde_json::json!({
            "ok": true,
            "raw": stdout.trim()
        }))
    })
}

pub fn orca_bin_path() -> Option<PathBuf> {
    probe().binary.map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_runtime_falls_back_to_local_mode() {
        let dispatch = dispatch_review_shards("review", &["src/pricing.py".into()]).unwrap();
        if !probe().available {
            assert_eq!(dispatch.mode, "local-concurrent");
        }
    }
}
