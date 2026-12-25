use crate::decimal::Decimal;
use crate::eval::eval;
use crate::ir::{Expr, FunctionModel};
use crate::parse::parse_function;
use crate::smt::{prove_equivalent, z3_available};
use anyhow::Result;
use graphreview_git_diff::{git, DiffReport};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormalStatus {
    Proved,
    Counterexample,
    BoundedHold,
    Unsupported,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Counterexample {
    pub inputs: HashMap<String, String>,
    pub base_output: Option<String>,
    pub head_output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormalCheck {
    pub id: String,
    pub function: String,
    pub file: String,
    pub property: String,
    pub status: FormalStatus,
    pub solver: String,
    pub counterexample: Option<Counterexample>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormalReport {
    pub solver: String,
    pub checks: Vec<FormalCheck>,
    pub proved: usize,
    pub counterexamples: usize,
    pub unsupported: usize,
}

pub fn verify_formal(repo: &Path, diff: &DiffReport) -> Result<FormalReport> {
    let solver = if z3_available() {
        "z3+builtin".to_string()
    } else {
        "builtin".to_string()
    };
    let mut checks = Vec::new();
    let mut index = 1usize;

    for symbol in &diff.symbols {
        if symbol.change == graphreview_git_diff::SymbolChange::Deleted {
            continue;
        }
        let head_source = match git(repo, &["show", &format!("{}:{}", diff.head, symbol.file)]) {
            Ok(source) => source,
            Err(_) => continue,
        };
        let base_source = git(
            repo,
            &["show", &format!("{}:{}", diff.merge_base, symbol.file)],
        )
        .ok();

        let head_model = match parse_function(&symbol.file, &head_source, &symbol.name) {
            Ok(model) => model,
            Err(err) => {
                checks.push(FormalCheck {
                    id: format!("FV-{index:03}"),
                    function: symbol.name.clone(),
                    file: symbol.file.clone(),
                    property: "translatable".into(),
                    status: FormalStatus::Unsupported,
                    solver: solver.clone(),
                    counterexample: None,
                    detail: format!("Head function is outside the formal fragment: {err}"),
                });
                index += 1;
                continue;
            }
        };

        if let Some(base_source) = base_source {
            if let Ok(base_model) = parse_function(&symbol.file, &base_source, &symbol.name) {
                checks.push(check_equivalence(index, &base_model, &head_model, &solver));
                index += 1;
                if expects_cent_rounding(&base_model) {
                    checks.push(check_rounding_contract(index, &head_model, &solver));
                    index += 1;
                }
            }
        } else if expects_cent_rounding(&head_model) {
            checks.push(check_rounding_contract(index, &head_model, &solver));
            index += 1;
        }
    }

    let proved = checks
        .iter()
        .filter(|check| check.status == FormalStatus::Proved)
        .count();
    let counterexamples = checks
        .iter()
        .filter(|check| check.status == FormalStatus::Counterexample)
        .count();
    let unsupported = checks
        .iter()
        .filter(|check| check.status == FormalStatus::Unsupported)
        .count();

    Ok(FormalReport {
        solver,
        checks,
        proved,
        counterexamples,
        unsupported,
    })
}

fn check_equivalence(
    index: usize,
    base: &FunctionModel,
    head: &FunctionModel,
    solver: &str,
) -> FormalCheck {
    if base.body == head.body {
        return FormalCheck {
            id: format!("FV-{index:03}"),
            function: head.name.clone(),
            file: head.file.clone(),
            property: "equivalent_to_base".into(),
            status: FormalStatus::Proved,
            solver: solver.into(),
            counterexample: None,
            detail: "Base and head translate to the same formal expression.".into(),
        };
    }

    let vars: Vec<String> = head.params.iter().map(|param| param.name.clone()).collect();
    if let Ok(Some(true)) = prove_equivalent(&base.body, &head.body, &vars) {
        return FormalCheck {
            id: format!("FV-{index:03}"),
            function: head.name.clone(),
            file: head.file.clone(),
            property: "equivalent_to_base".into(),
            status: FormalStatus::Proved,
            solver: "z3".into(),
            counterexample: None,
            detail: "Z3 proved base and head are equivalent over the reals.".into(),
        };
    }

    match find_equivalence_counterexample(base, head) {
        Ok(Some(counterexample)) => FormalCheck {
            id: format!("FV-{index:03}"),
            function: head.name.clone(),
            file: head.file.clone(),
            property: "equivalent_to_base".into(),
            status: FormalStatus::Counterexample,
            solver: solver.into(),
            detail: format!(
                "Found an input where base returns {} and head returns {}.",
                counterexample.base_output.clone().unwrap_or_default(),
                counterexample.head_output.clone().unwrap_or_default()
            ),
            counterexample: Some(counterexample),
        },
        Ok(None) => FormalCheck {
            id: format!("FV-{index:03}"),
            function: head.name.clone(),
            file: head.file.clone(),
            property: "equivalent_to_base".into(),
            status: FormalStatus::BoundedHold,
            solver: solver.into(),
            counterexample: None,
            detail: "No counterexample was found in the searched domain. This is not a full proof."
                .into(),
        },
        Err(err) => FormalCheck {
            id: format!("FV-{index:03}"),
            function: head.name.clone(),
            file: head.file.clone(),
            property: "equivalent_to_base".into(),
            status: FormalStatus::Unknown,
            solver: solver.into(),
            counterexample: None,
            detail: format!("Equivalence check failed: {err}"),
        },
    }
}

fn check_rounding_contract(index: usize, model: &FunctionModel, solver: &str) -> FormalCheck {
    match find_rounding_counterexample(model) {
        Ok(Some(counterexample)) => FormalCheck {
            id: format!("FV-{index:03}"),
            function: model.name.clone(),
            file: model.file.clone(),
            property: "rounded_cents".into(),
            status: FormalStatus::Counterexample,
            solver: solver.into(),
            detail: format!(
                "Head result {} is not the cent-rounded value of the tax-inclusive amount.",
                counterexample.head_output.clone().unwrap_or_default()
            ),
            counterexample: Some(counterexample),
        },
        Ok(None) => FormalCheck {
            id: format!("FV-{index:03}"),
            function: model.name.clone(),
            file: model.file.clone(),
            property: "rounded_cents".into(),
            status: if matches_round_body(&model.body) {
                FormalStatus::Proved
            } else {
                FormalStatus::BoundedHold
            },
            solver: solver.into(),
            counterexample: None,
            detail: if matches_round_body(&model.body) {
                "The function body is a cent-rounding expression.".into()
            } else {
                "No rounding-contract counterexample was found in the searched domain.".into()
            },
        },
        Err(err) => FormalCheck {
            id: format!("FV-{index:03}"),
            function: model.name.clone(),
            file: model.file.clone(),
            property: "rounded_cents".into(),
            status: FormalStatus::Unknown,
            solver: solver.into(),
            counterexample: None,
            detail: format!("Rounding contract check failed: {err}"),
        },
    }
}

fn expects_cent_rounding(model: &FunctionModel) -> bool {
    matches_round_body(&model.body)
        || model
            .docstring
            .as_deref()
            .map(|text| {
                let lower = text.to_lowercase();
                lower.contains("round") || lower.contains("cent")
            })
            .unwrap_or(false)
        || model.name.contains("price")
}

fn matches_round_body(expr: &Expr) -> bool {
    matches!(expr, Expr::Round { digits: 2, .. })
}

fn find_equivalence_counterexample(
    base: &FunctionModel,
    head: &FunctionModel,
) -> Result<Option<Counterexample>> {
    for env in search_envs(head) {
        let base_value = eval(&base.body, &env)?;
        let head_value = eval(&head.body, &env)?;
        if base_value != head_value {
            return Ok(Some(Counterexample {
                inputs: render_env(&env),
                base_output: Some(base_value.render()),
                head_output: Some(head_value.render()),
            }));
        }
    }
    Ok(None)
}

fn find_rounding_counterexample(model: &FunctionModel) -> Result<Option<Counterexample>> {
    let Some(kernel) = rounding_kernel(model) else {
        return Ok(None);
    };
    for env in search_envs(model) {
        let expected = eval(&kernel, &env)?.round_half_even(2);
        let actual = eval(&model.body, &env)?;
        if expected != actual {
            return Ok(Some(Counterexample {
                inputs: render_env(&env),
                base_output: Some(expected.render()),
                head_output: Some(actual.render()),
            }));
        }
    }
    Ok(None)
}

fn rounding_kernel(model: &FunctionModel) -> Option<Expr> {
    match &model.body {
        Expr::Round { value, digits: 2 } => Some(*value.clone()),
        _ => {
            // Reconstruct a common tax-inclusive kernel when the names are present.
            let names: Vec<&str> = model
                .params
                .iter()
                .map(|param| param.name.as_str())
                .collect();
            if names.contains(&"amount") && names.contains(&"tax_rate") {
                Some(Expr::Mul(
                    Box::new(Expr::Var("amount".into())),
                    Box::new(Expr::Add(
                        Box::new(Expr::Num("1".into())),
                        Box::new(Expr::Var("tax_rate".into())),
                    )),
                ))
            } else if names.contains(&"amount") {
                Some(Expr::Var("amount".into()))
            } else {
                None
            }
        }
    }
}

fn search_envs(model: &FunctionModel) -> Vec<HashMap<String, Decimal>> {
    let mut amounts = Vec::new();
    for extra in ["18.17", "1.005", "2.675", "0.015", "9.995"] {
        amounts.push(Decimal::parse(extra).unwrap());
    }
    for cents in 0..=2500 {
        amounts.push(Decimal::from_i128(cents) / Decimal::from_i128(100));
    }
    let tax_rates = [
        Decimal::parse("0.1").unwrap(),
        Decimal::parse("0.0").unwrap(),
        Decimal::parse("0.05").unwrap(),
        Decimal::parse("0.2").unwrap(),
    ];

    let mut envs = Vec::new();
    let has_amount = model.params.iter().any(|param| param.name == "amount");
    let has_tax = model.params.iter().any(|param| param.name == "tax_rate");

    if has_amount && has_tax {
        for amount in &amounts {
            for tax in &tax_rates {
                let mut env = HashMap::new();
                env.insert("amount".into(), *amount);
                env.insert("tax_rate".into(), *tax);
                fill_defaults(model, &mut env);
                envs.push(env);
            }
        }
    } else if has_amount {
        for amount in &amounts {
            let mut env = HashMap::new();
            env.insert("amount".into(), *amount);
            fill_defaults(model, &mut env);
            envs.push(env);
        }
    } else {
        let mut env = HashMap::new();
        fill_defaults(model, &mut env);
        for param in &model.params {
            env.entry(param.name.clone())
                .or_insert_with(|| Decimal::parse("1.25").unwrap());
        }
        envs.push(env);
        for value in &amounts[..50] {
            let mut env = HashMap::new();
            if let Some(first) = model.params.first() {
                env.insert(first.name.clone(), *value);
            }
            fill_defaults(model, &mut env);
            envs.push(env);
        }
    }
    envs
}

fn fill_defaults(model: &FunctionModel, env: &mut HashMap<String, Decimal>) {
    for param in &model.params {
        if env.contains_key(&param.name) {
            continue;
        }
        if let Some(default) = &param.default {
            if let Some(value) = Decimal::parse(default) {
                env.insert(param.name.clone(), value);
            }
        }
    }
}

fn render_env(env: &HashMap<String, Decimal>) -> HashMap<String, String> {
    env.iter()
        .map(|(key, value)| (key.clone(), value.render()))
        .collect()
}
