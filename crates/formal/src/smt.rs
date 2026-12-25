use crate::ir::Expr;
use anyhow::Result;
use std::io::Write;
use std::process::{Command, Stdio};

pub fn z3_available() -> bool {
    Command::new("z3")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub fn prove_equivalent(base: &Expr, head: &Expr, vars: &[String]) -> Result<Option<bool>> {
    if !z3_available() || base.uses_rounding_ops() || head.uses_rounding_ops() {
        return Ok(None);
    }
    let mut script = String::from("(set-logic QF_NRA)\n");
    for var in vars {
        script.push_str(&format!("(declare-const {var} Real)\n"));
    }
    script.push_str(&format!(
        "(assert (not (= {} {})))\n(check-sat)\n",
        to_smt(base),
        to_smt(head)
    ));
    let mut child = Command::new("z3")
        .args(["-in", "-T:2"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.as_mut().unwrap().write_all(script.as_bytes())?;
    let output = child.wait_with_output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if stdout.contains("unsat") {
        Ok(Some(true))
    } else if stdout.contains("sat") {
        Ok(Some(false))
    } else {
        Ok(None)
    }
}

fn to_smt(expr: &Expr) -> String {
    match expr {
        Expr::Var(name) => name.clone(),
        Expr::Num(text) => {
            if text.contains('.') {
                text.clone()
            } else {
                format!("{text}.0")
            }
        }
        Expr::Add(a, b) => format!("(+ {} {})", to_smt(a), to_smt(b)),
        Expr::Sub(a, b) => format!("(- {} {})", to_smt(a), to_smt(b)),
        Expr::Mul(a, b) => format!("(* {} {})", to_smt(a), to_smt(b)),
        Expr::Div(a, b) => format!("(/ {} {})", to_smt(a), to_smt(b)),
        Expr::Neg(inner) => format!("(- {})", to_smt(inner)),
        Expr::Round { value, .. } | Expr::Trunc(value) => to_smt(value),
    }
}
