use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use graphreview_core::{
    evaluate_policies, promote_policies, run_assess, run_diff, run_formal, run_gate, run_impact,
    run_review, run_verify, GateInput, PipelineOptions,
};
use std::path::PathBuf;
use std::process::Command;

#[derive(Parser)]
#[command(
    name = "graphreview",
    version,
    about = "See what your code changes actually affect."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Extract changed files, lines, and symbols.
    Diff {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long, default_value = "HEAD")]
        head: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Build the impact graph for the current change.
    Impact {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long, default_value = "HEAD")]
        head: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value_t = 0)]
        depth: usize,
    },
    /// Assess history links, reliability, value, outlook, and security.
    Assess {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Merge gate: impact, scoped review, sandboxed repo tests, recommendation.
    Gate {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        head: Option<String>,
        #[arg(long)]
        diff: Option<PathBuf>,
    },
    /// Run graph analysis, review, verification, and write reports.
    Review {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long, default_value = "HEAD")]
        head: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value_t = 0)]
        depth: usize,
        #[arg(long)]
        skip_verify: bool,
    },
    /// Check changed functions with formal equivalence and contracts.
    Formal {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long, default_value = "HEAD")]
        head: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Run selected tests on base and head.
    Verify {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long, default_value = "HEAD")]
        head: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Print or open the last report.
    Report {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        open: bool,
        #[arg(long, default_value = "markdown")]
        format: String,
    },
    /// Score traversal policies on the current repository.
    Eval {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value = "test_invoice_rounding")]
        expected_test: String,
        /// Promote the winning policy only after the holdout replay selects the expected test.
        #[arg(long)]
        promote: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Diff { base, head, repo } => {
            let mut options = PipelineOptions::new(repo, base);
            options.head = head;
            let report = run_diff(&options)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::Impact {
            base,
            head,
            repo,
            depth,
        } => {
            let mut options = PipelineOptions::new(repo, base);
            options.head = head;
            options.max_depth = depth;
            let (_diff, _graph, impact) = run_impact(&options)?;
            println!("{}", serde_json::to_string_pretty(&impact)?);
        }
        Commands::Assess { repo, limit } => {
            let report = run_assess(&repo, limit)?;
            print!(
                "{}",
                std::fs::read_to_string(repo.join(".graphreview/assess.md")).unwrap_or_default()
            );
            let _ = report;
        }
        Commands::Gate {
            repo,
            base,
            head,
            diff,
        } => {
            let report = run_gate(&GateInput {
                repo: repo.clone(),
                base,
                head,
                diff_file: diff,
            })?;
            println!("{}", report.recommendation_label);
            print!(
                "{}",
                std::fs::read_to_string(repo.join(".graphreview/gate.md")).unwrap_or_default()
            );
        }
        Commands::Review {
            base,
            head,
            repo,
            depth,
            skip_verify,
        } => {
            let mut options = PipelineOptions::new(&repo, base);
            options.head = head;
            options.max_depth = depth;
            options.skip_verify = skip_verify;
            let report = run_review(&options)?;
            println!(
                "GraphReview finished: {} verified regression(s), report at {}/.graphreview/report.html",
                report.metrics.verified_regressions,
                repo.display()
            );
            println!("{}", serde_json::to_string_pretty(&report.metrics)?);
        }
        Commands::Formal { base, head, repo } => {
            let mut options = PipelineOptions::new(repo, base);
            options.head = head;
            let report = run_formal(&options)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::Verify { base, head, repo } => {
            let mut options = PipelineOptions::new(repo, base);
            options.head = head;
            let report = run_verify(&options)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::Report { repo, open, format } => {
            let dir = repo.join(".graphreview");
            let path = match format.as_str() {
                "json" => dir.join("report.json"),
                "html" => dir.join("report.html"),
                _ => dir.join("report.md"),
            };
            let body = std::fs::read_to_string(&path)
                .with_context(|| format!("missing report {}", path.display()))?;
            if format != "html" {
                print!("{body}");
            } else {
                println!("{}", path.display());
            }
            if open {
                open_report(&dir.join("report.html"))?;
            }
        }
        Commands::Eval {
            base,
            repo,
            expected_test,
            promote,
        } => {
            if promote {
                let promotion = promote_policies(&repo, &base, &expected_test)?;
                println!("{}", serde_json::to_string_pretty(&promotion)?);
            } else {
                let scores = evaluate_policies(&repo, &base, &expected_test)?;
                println!("{}", serde_json::to_string_pretty(&scores)?);
            }
        }
    }
    Ok(())
}

fn open_report(path: &PathBuf) -> Result<()> {
    let path_str = path.to_string_lossy();
    let candidates = [
        ("xdg-open", vec![path_str.as_ref()]),
        ("open", vec![path_str.as_ref()]),
    ];
    for (bin, args) in candidates {
        if Command::new(bin)
            .args(&args)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Ok(());
        }
    }
    println!("Open {}", path.display());
    Ok(())
}
