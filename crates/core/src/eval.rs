use crate::pipeline::{run_impact, PipelineOptions};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    pub id: String,
    pub description: String,
    pub max_depth: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyScore {
    pub policy_id: String,
    pub related_tests: usize,
    pub affected_functions: usize,
    pub selected_expected_test: bool,
    pub score: f64,
}

pub fn default_policies() -> Vec<Policy> {
    vec![
        Policy {
            id: "A".into(),
            description: "Fixed reverse walk of three caller levels".into(),
            max_depth: 3,
        },
        Policy {
            id: "B".into(),
            description: "Deeper walk for library-style helpers".into(),
            max_depth: 6,
        },
        Policy {
            id: "C".into(),
            description: "Wide walk that prefers covering tests over extra hops".into(),
            max_depth: 8,
        },
    ]
}

pub fn evaluate_policies(repo: &Path, base: &str, expected_test: &str) -> Result<Vec<PolicyScore>> {
    let mut scores = Vec::new();
    for policy in default_policies() {
        let mut options = PipelineOptions::new(repo, base);
        options.max_depth = policy.max_depth;
        options.skip_verify = true;
        let (_diff, _graph, impact) = run_impact(&options)?;
        let selected_expected_test = impact
            .related_tests
            .iter()
            .any(|test| test.name == expected_test);
        let related_tests = impact.related_tests.len();
        let affected = impact.direct_callers.len() + impact.transitive_callers.len();
        let recall = if selected_expected_test { 1.0 } else { 0.0 };
        let cost = (related_tests as f64 * 0.05) + (affected as f64 * 0.01);
        scores.push(PolicyScore {
            policy_id: policy.id,
            related_tests,
            affected_functions: affected,
            selected_expected_test,
            score: recall - cost,
        });
    }
    scores.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap()
            .then(a.policy_id.cmp(&b.policy_id))
    });
    Ok(scores)
}
