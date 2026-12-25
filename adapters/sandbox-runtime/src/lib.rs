use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxSettings {
    pub filesystem: FilesystemSettings,
    pub network: NetworkSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilesystemSettings {
    #[serde(rename = "allowWrite")]
    pub allow_write: Vec<String>,
    #[serde(rename = "denyWrite")]
    pub deny_write: Vec<String>,
    #[serde(rename = "denyRead")]
    pub deny_read: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkSettings {
    #[serde(rename = "allowedDomains")]
    pub allowed_domains: Vec<String>,
    #[serde(rename = "deniedDomains")]
    pub denied_domains: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CommandResult {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u128,
    pub sandbox: String,
}

impl Default for SandboxSettings {
    fn default() -> Self {
        Self {
            filesystem: FilesystemSettings {
                allow_write: vec![".".into(), "/tmp".into()],
                deny_write: vec![],
                deny_read: vec!["~/.ssh".into(), "~/.aws".into(), "~/.config/gcloud".into()],
            },
            network: NetworkSettings {
                allowed_domains: vec![],
                denied_domains: vec![],
            },
        }
    }
}

pub fn srt_available() -> bool {
    srt_bin().is_some()
}

pub fn srt_bin() -> Option<PathBuf> {
    if Command::new("srt")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
    {
        return Some(PathBuf::from("srt"));
    }
    if let Ok(home) = std::env::var("HOME") {
        let candidate = PathBuf::from(home).join(".local/bin/srt");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

pub fn write_settings(path: &Path, settings: &SandboxSettings) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(settings)?)?;
    Ok(())
}

pub fn run_command(
    cwd: &Path,
    program: &str,
    args: &[String],
    settings_path: Option<&Path>,
    timeout: Duration,
) -> Result<CommandResult> {
    let started = Instant::now();
    let real_home = std::env::var("HOME").unwrap_or_else(|_| cwd.display().to_string());
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let (mut command, sandbox) = if let (Some(bin), Some(settings)) = (srt_bin(), settings_path) {
        let mut command = Command::new(bin);
        command.arg("--settings").arg(settings).arg("--");
        command.arg(program);
        command.args(args);
        (command, "srt".to_string())
    } else {
        let mut command = Command::new(program);
        command.args(args);
        (command, "local-restricted".to_string())
    };

    command
        .current_dir(cwd)
        .env_clear()
        .env("PATH", path)
        .env("HOME", real_home)
        .env("LANG", "C.UTF-8")
        .env("PYTHONPATH", python_path(cwd))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let result = wait_for_command(command, sandbox.clone(), started, timeout, program)?;
    if sandbox == "srt" && srt_setup_failed(&result) {
        let mut fallback = Command::new(program);
        fallback.args(args);
        fallback
            .current_dir(cwd)
            .env_clear()
            .env(
                "PATH",
                std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
            )
            .env(
                "HOME",
                std::env::var("HOME").unwrap_or_else(|_| cwd.display().to_string()),
            )
            .env("LANG", "C.UTF-8")
            .env("PYTHONPATH", python_path(cwd))
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        return wait_for_command(
            fallback,
            "local-restricted".into(),
            Instant::now(),
            timeout,
            program,
        );
    }
    Ok(result)
}

fn python_path(cwd: &Path) -> String {
    let src = cwd.join("src");
    if src.is_dir() {
        format!("{}:{}", src.display(), cwd.display())
    } else {
        cwd.display().to_string()
    }
}

fn srt_setup_failed(result: &CommandResult) -> bool {
    result.status != 0
        && (result.stderr.contains("does not hold a valid config")
            || result.stderr.contains("Sandbox dependencies not available")
            || result.stderr.contains("bubblewrap")
            || result.stdout.contains("Sandbox dependencies not available"))
}

fn wait_for_command(
    mut command: Command,
    sandbox: String,
    started: Instant,
    timeout: Duration,
    program: &str,
) -> Result<CommandResult> {
    let mut child = command
        .spawn()
        .with_context(|| format!("failed to spawn {program}"))?;
    let mut stdout_handle = child.stdout.take();
    let mut stderr_handle = child.stderr.take();

    loop {
        if let Some(status) = child.try_wait()? {
            let mut stdout = String::new();
            let mut stderr = String::new();
            if let Some(handle) = stdout_handle.as_mut() {
                handle.read_to_string(&mut stdout)?;
            }
            if let Some(handle) = stderr_handle.as_mut() {
                handle.read_to_string(&mut stderr)?;
            }
            return Ok(CommandResult {
                status: status.code().unwrap_or(1),
                stdout,
                stderr,
                duration_ms: started.elapsed().as_millis(),
                sandbox,
            });
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(CommandResult {
                status: 124,
                stdout: String::new(),
                stderr: format!("command timed out after {}s", timeout.as_secs()),
                duration_ms: started.elapsed().as_millis(),
                sandbox,
            });
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
