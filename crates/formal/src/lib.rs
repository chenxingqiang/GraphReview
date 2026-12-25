mod check;
mod decimal;
mod eval;
mod ir;
mod parse;
mod smt;

pub use check::{verify_formal, Counterexample, FormalCheck, FormalReport, FormalStatus};
pub use parse::parse_function;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::FormalStatus;
    use crate::decimal::Decimal;
    use crate::eval::eval;
    use std::collections::HashMap;

    #[test]
    fn parses_and_evaluates_pricing_functions() {
        let base = parse_function(
            "src/pricing.py",
            "def calculate_price(amount: float, tax_rate: float = 0.1) -> float:\n    \"\"\"Return a tax-inclusive price rounded to cents.\"\"\"\n    return round(amount * (1 + tax_rate), 2)\n",
            "calculate_price",
        )
        .unwrap();
        let head = parse_function(
            "src/pricing.py",
            "def calculate_price(amount: float, tax_rate: float = 0.1) -> float:\n    \"\"\"Return a tax-inclusive price truncated to cents.\"\"\"\n    return int(amount * (1 + tax_rate) * 100) / 100\n",
            "calculate_price",
        )
        .unwrap();
        let mut env = HashMap::new();
        env.insert("amount".into(), Decimal::parse("18.17").unwrap());
        env.insert("tax_rate".into(), Decimal::parse("0.1").unwrap());
        assert_eq!(eval(&base.body, &env).unwrap().render(), "19.99");
        assert_eq!(eval(&head.body, &env).unwrap().render(), "19.98");
    }

    #[test]
    fn finds_equivalence_counterexample_for_rounding_change() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        let repo = dir.path();
        run_git(repo, &["init", "-b", "main"]);
        std::fs::write(
            repo.join("src/pricing.py"),
            "def calculate_price(amount: float, tax_rate: float = 0.1) -> float:\n    \"\"\"Return a tax-inclusive price rounded to cents.\"\"\"\n    return round(amount * (1 + tax_rate), 2)\n",
        )
        .unwrap();
        run_git(repo, &["add", "."]);
        run_git(repo, &["commit", "-m", "base"]);
        run_git(repo, &["checkout", "-b", "change"]);
        std::fs::write(
            repo.join("src/pricing.py"),
            "def calculate_price(amount: float, tax_rate: float = 0.1) -> float:\n    \"\"\"Return a tax-inclusive price truncated to cents.\"\"\"\n    return int(amount * (1 + tax_rate) * 100) / 100\n",
        )
        .unwrap();
        run_git(repo, &["add", "."]);
        run_git(repo, &["commit", "-m", "head"]);

        let diff = graphreview_git_diff::analyze_diff(repo, "main", "HEAD").unwrap();
        let report = verify_formal(repo, &diff).unwrap();
        assert!(
            report.checks.iter().any(|check| {
                check.property == "equivalent_to_base"
                    && check.status == FormalStatus::Counterexample
            }),
            "{report:?}"
        );
        assert!(
            report.checks.iter().any(|check| {
                check.property == "rounded_cents" && check.status == FormalStatus::Counterexample
            }),
            "{report:?}"
        );
        assert!(report.counterexamples >= 2);
    }

    fn run_git(repo: &std::path::Path, args: &[&str]) {
        let output = std::process::Command::new("git")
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
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
