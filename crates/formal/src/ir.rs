use crate::decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Expr {
    Var(String),
    Num(String),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Round { value: Box<Expr>, digits: u32 },
    Trunc(Box<Expr>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionModel {
    pub name: String,
    pub file: String,
    pub params: Vec<Param>,
    pub body: Expr,
    pub docstring: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub default: Option<String>,
}

impl Expr {
    pub fn uses_rounding_ops(&self) -> bool {
        match self {
            Expr::Round { .. } | Expr::Trunc(_) => true,
            Expr::Var(_) | Expr::Num(_) => false,
            Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) => {
                a.uses_rounding_ops() || b.uses_rounding_ops()
            }
            Expr::Neg(inner) => inner.uses_rounding_ops(),
        }
    }

    pub fn numeral(value: Decimal) -> Self {
        Expr::Num(value.render())
    }
}
