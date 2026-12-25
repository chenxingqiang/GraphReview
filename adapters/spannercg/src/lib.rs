use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphBackendStatus {
    pub name: String,
    pub available: bool,
    pub detail: String,
}

pub fn probe() -> Result<GraphBackendStatus> {
    match Command::new("spannercg").arg("--version").output() {
        Ok(output) if output.status.success() => Ok(GraphBackendStatus {
            name: "spannercg".into(),
            available: true,
            detail: String::from_utf8_lossy(&output.stdout).trim().to_string(),
        }),
        Ok(output) => Ok(GraphBackendStatus {
            name: "spannercg".into(),
            available: false,
            detail: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        }),
        Err(_) => Ok(GraphBackendStatus {
            name: "local".into(),
            available: true,
            detail: "SpannerCG is not installed; using the local SQLite graph backend.".into(),
        }),
    }
}
