use crate::eval::{default_policies, evaluate_policies, Policy, PolicyScore};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Outcome {
    pub head: String,
    pub policy_id: String,
    pub max_depth: usize,
    pub selected_tests: Vec<String>,
    pub recommendation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Promotion {
    pub promoted: bool,
    pub holdout_passed: bool,
    pub winner: String,
    pub previous: String,
    pub reason: String,
    pub scores: Vec<PolicyScore>,
}

pub fn rsi_dir(repo: &Path) -> PathBuf {
    repo.join(".graphreview").join("rsi")
}

pub fn load_active_policy(repo: &Path) -> Policy {
    let active = rsi_dir(repo).join("active.json");
    if let Ok(raw) = std::fs::read_to_string(active) {
        if let Ok(policy) = serde_json::from_str::<Policy>(&raw) {
            return policy;
        }
    }
    default_policies()
        .into_iter()
        .find(|policy| policy.id == "B")
        .unwrap_or(Policy {
            id: "B".into(),
            description: "Deeper walk for library-style helpers".into(),
            max_depth: 6,
        })
}

pub fn record_outcome(repo: &Path, outcome: &Outcome) -> Result<()> {
    let dir = rsi_dir(repo);
    std::fs::create_dir_all(&dir)?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("outcomes.jsonl"))
        .context("failed to open RSI outcome log")?;
    writeln!(file, "{}", serde_json::to_string(outcome)?)?;
    Ok(())
}

fn holdout_selects(repo: &Path, base: &str, policy_id: &str, expected_test: &str) -> Result<bool> {
    let policy = default_policies()
        .into_iter()
        .find(|policy| policy.id == policy_id)
        .context("holdout policy is missing")?;
    let mut options = crate::pipeline::PipelineOptions::new(repo, base);
    options.max_depth = policy.max_depth;
    options.skip_verify = true;
    let (_diff, _graph, impact) = crate::pipeline::run_impact(&options)?;
    Ok(impact
        .related_tests
        .iter()
        .any(|test| test.name == expected_test)
        || impact
            .selected_tests
            .iter()
            .any(|test| test.name == expected_test))
}

pub fn promote_policies(repo: &Path, base: &str, expected_test: &str) -> Result<Promotion> {
    let scores = evaluate_policies(repo, base, expected_test)?;
    let previous = load_active_policy(repo);
    let winner = scores
        .first()
        .cloned()
        .context("no policy scores were produced")?;
    let holdout_passed = holdout_selects(repo, base, &winner.policy_id, expected_test)?;
    let previous_score = scores
        .iter()
        .find(|score| score.policy_id == previous.id)
        .map(|score| score.score)
        .unwrap_or(f64::NEG_INFINITY);
    let improved = winner.score > previous_score;
    let promoted = holdout_passed && improved;
    let reason = if !holdout_passed {
        format!("holdout missed expected test {expected_test}")
    } else if !improved {
        format!(
            "winner {} did not beat active policy {}",
            winner.policy_id, previous.id
        )
    } else {
        format!(
            "promoted {} after holdout selected {expected_test}",
            winner.policy_id
        )
    };

    let dir = rsi_dir(repo);
    std::fs::create_dir_all(&dir)?;
    if promoted {
        let policy = default_policies()
            .into_iter()
            .find(|policy| policy.id == winner.policy_id)
            .context("winning policy is missing")?;
        std::fs::write(dir.join("active.json"), serde_json::to_vec_pretty(&policy)?)?;
    }
    let promotion = Promotion {
        promoted,
        holdout_passed,
        winner: winner.policy_id,
        previous: previous.id,
        reason,
        scores,
    };
    std::fs::write(
        dir.join("promotion.json"),
        serde_json::to_vec_pretty(&promotion)?,
    )?;
    Ok(promotion)
}
