use crate::decimal::Decimal;
use crate::ir::Expr;
use anyhow::{anyhow, Result};
use std::collections::HashMap;

pub fn eval(expr: &Expr, env: &HashMap<String, Decimal>) -> Result<Decimal> {
    match expr {
        Expr::Var(name) => env
            .get(name)
            .copied()
            .ok_or_else(|| anyhow!("unbound variable {name}")),
        Expr::Num(text) => Decimal::parse(text).ok_or_else(|| anyhow!("invalid number {text}")),
        Expr::Add(a, b) => Ok(eval(a, env)? + eval(b, env)?),
        Expr::Sub(a, b) => Ok(eval(a, env)? - eval(b, env)?),
        Expr::Mul(a, b) => Ok(eval(a, env)? * eval(b, env)?),
        Expr::Div(a, b) => {
            let denom = eval(b, env)?;
            if denom == Decimal::zero() {
                return Err(anyhow!("division by zero"));
            }
            Ok(eval(a, env)? / denom)
        }
        Expr::Neg(inner) => Ok(-eval(inner, env)?),
        Expr::Round { value, digits } => Ok(eval(value, env)?.round_half_even(*digits)),
        Expr::Trunc(inner) => Ok(eval(inner, env)?.trunc_toward_zero()),
    }
}
