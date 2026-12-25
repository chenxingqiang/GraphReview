use crate::ir::{Expr, FunctionModel, Param};
use anyhow::{anyhow, Result};
use tree_sitter::{Node, Parser};

pub fn parse_function(file: &str, source: &str, name: &str) -> Result<FunctionModel> {
    if file.ends_with(".py") {
        parse_python(file, source, name)
    } else if file.ends_with(".ts") || file.ends_with(".js") || file.ends_with(".tsx") {
        parse_typescript(file, source, name)
    } else {
        Err(anyhow!(
            "formal checking supports Python and TypeScript only"
        ))
    }
}

fn parse_python(file: &str, source: &str, name: &str) -> Result<FunctionModel> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .map_err(|err| anyhow!("python grammar: {err}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("failed to parse {file}"))?;
    let function = find_named(tree.root_node(), source, "function_definition", name)
        .ok_or_else(|| anyhow!("function {name} not found in {file}"))?;
    let params = python_params(function, source)?;
    let body_node = function
        .child_by_field_name("body")
        .ok_or_else(|| anyhow!("missing body for {name}"))?;
    let ret = find_return(body_node).ok_or_else(|| anyhow!("{name} has no return expression"))?;
    let expr_node = ret
        .named_child(0)
        .ok_or_else(|| anyhow!("{name} return is empty"))?;
    Ok(FunctionModel {
        name: name.to_string(),
        file: file.to_string(),
        params,
        body: python_expr(expr_node, source)?,
        docstring: python_docstring(body_node, source),
    })
}

fn parse_typescript(file: &str, source: &str, name: &str) -> Result<FunctionModel> {
    let mut parser = Parser::new();
    let language = if file.ends_with(".tsx") {
        tree_sitter_typescript::LANGUAGE_TSX
    } else {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    };
    parser
        .set_language(&language.into())
        .map_err(|err| anyhow!("typescript grammar: {err}"))?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("failed to parse {file}"))?;
    let function = find_named(tree.root_node(), source, "function_declaration", name)
        .ok_or_else(|| anyhow!("function {name} not found in {file}"))?;
    let params = ts_params(function, source)?;
    let body_node = function
        .child_by_field_name("body")
        .ok_or_else(|| anyhow!("missing body for {name}"))?;
    let ret = find_return(body_node).ok_or_else(|| anyhow!("{name} has no return expression"))?;
    let expr_node = ret
        .named_child(0)
        .ok_or_else(|| anyhow!("{name} return is empty"))?;
    Ok(FunctionModel {
        name: name.to_string(),
        file: file.to_string(),
        params,
        body: ts_expr(expr_node, source)?,
        docstring: None,
    })
}

fn find_named<'a>(node: Node<'a>, source: &str, kind: &str, name: &str) -> Option<Node<'a>> {
    if node.kind() == kind {
        if let Some(name_node) = node.child_by_field_name("name") {
            if name_node.utf8_text(source.as_bytes()).ok() == Some(name) {
                return Some(node);
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if let Some(found) = find_named(child, source, kind, name) {
            return Some(found);
        }
    }
    None
}

fn find_return(node: Node) -> Option<Node> {
    if node.kind() == "return_statement" {
        return Some(node);
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if let Some(found) = find_return(child) {
            return Some(found);
        }
    }
    None
}

fn python_params(function: Node, source: &str) -> Result<Vec<Param>> {
    let params_node = function
        .child_by_field_name("parameters")
        .ok_or_else(|| anyhow!("missing parameters"))?;
    let mut params = Vec::new();
    let mut cursor = params_node.walk();
    for child in params_node.named_children(&mut cursor) {
        match child.kind() {
            "identifier" => params.push(Param {
                name: child.utf8_text(source.as_bytes())?.to_string(),
                default: None,
            }),
            "default_parameter" | "typed_default_parameter" => {
                let name = child
                    .child_by_field_name("name")
                    .ok_or_else(|| anyhow!("default parameter missing name"))?;
                let value = child
                    .child_by_field_name("value")
                    .ok_or_else(|| anyhow!("default parameter missing value"))?;
                params.push(Param {
                    name: name.utf8_text(source.as_bytes())?.to_string(),
                    default: Some(value.utf8_text(source.as_bytes())?.to_string()),
                });
            }
            "typed_parameter" => {
                let ident = child
                    .named_child(0)
                    .ok_or_else(|| anyhow!("typed parameter missing name"))?;
                params.push(Param {
                    name: ident.utf8_text(source.as_bytes())?.to_string(),
                    default: None,
                });
            }
            _ => {}
        }
    }
    Ok(params)
}

fn ts_params(function: Node, source: &str) -> Result<Vec<Param>> {
    let params_node = function
        .child_by_field_name("parameters")
        .ok_or_else(|| anyhow!("missing parameters"))?;
    let mut params = Vec::new();
    let mut cursor = params_node.walk();
    for child in params_node.named_children(&mut cursor) {
        let ident = if child.kind() == "required_parameter" || child.kind() == "optional_parameter"
        {
            child
                .child_by_field_name("pattern")
                .or_else(|| child.named_child(0))
        } else {
            Some(child)
        };
        if let Some(ident) = ident {
            if ident.kind() == "identifier" {
                params.push(Param {
                    name: ident.utf8_text(source.as_bytes())?.to_string(),
                    default: None,
                });
            }
        }
    }
    Ok(params)
}

fn python_docstring(body: Node, source: &str) -> Option<String> {
    let first = body.named_child(0)?;
    if first.kind() == "expression_statement" {
        let expr = first.named_child(0)?;
        if expr.kind() == "string" {
            return expr
                .utf8_text(source.as_bytes())
                .ok()
                .map(|s| s.to_string());
        }
    }
    None
}

fn python_expr(node: Node, source: &str) -> Result<Expr> {
    match node.kind() {
        "identifier" => Ok(Expr::Var(node.utf8_text(source.as_bytes())?.to_string())),
        "integer" | "float" => Ok(Expr::Num(node.utf8_text(source.as_bytes())?.to_string())),
        "parenthesized_expression" => python_expr(
            node.named_child(0)
                .ok_or_else(|| anyhow!("empty parentheses"))?,
            source,
        ),
        "unary_operator" => {
            let op = node
                .child(0)
                .ok_or_else(|| anyhow!("missing unary operator"))?;
            let arg = node
                .child_by_field_name("argument")
                .or_else(|| node.named_child(0))
                .ok_or_else(|| anyhow!("missing unary argument"))?;
            if op.utf8_text(source.as_bytes())? == "-" {
                Ok(Expr::Neg(Box::new(python_expr(arg, source)?)))
            } else {
                python_expr(arg, source)
            }
        }
        "binary_operator" => {
            let left = python_expr(
                node.child_by_field_name("left")
                    .ok_or_else(|| anyhow!("missing left operand"))?,
                source,
            )?;
            let right = python_expr(
                node.child_by_field_name("right")
                    .ok_or_else(|| anyhow!("missing right operand"))?,
                source,
            )?;
            let op = node
                .child_by_field_name("operator")
                .ok_or_else(|| anyhow!("missing operator"))?
                .utf8_text(source.as_bytes())?;
            binary(op, left, right)
        }
        "call" => {
            let func = node
                .child_by_field_name("function")
                .ok_or_else(|| anyhow!("missing callee"))?;
            let name = func.utf8_text(source.as_bytes())?;
            let args = node
                .child_by_field_name("arguments")
                .ok_or_else(|| anyhow!("missing arguments"))?;
            call_expr(name, args, source, true)
        }
        other => Err(anyhow!("unsupported Python expression {other}")),
    }
}

fn ts_expr(node: Node, source: &str) -> Result<Expr> {
    match node.kind() {
        "identifier" => Ok(Expr::Var(node.utf8_text(source.as_bytes())?.to_string())),
        "number" => Ok(Expr::Num(node.utf8_text(source.as_bytes())?.to_string())),
        "parenthesized_expression" => ts_expr(
            node.named_child(0)
                .ok_or_else(|| anyhow!("empty parentheses"))?,
            source,
        ),
        "unary_expression" => {
            let arg = node
                .child_by_field_name("argument")
                .or_else(|| node.named_child(0))
                .ok_or_else(|| anyhow!("missing unary argument"))?;
            Ok(Expr::Neg(Box::new(ts_expr(arg, source)?)))
        }
        "binary_expression" => {
            let left = ts_expr(
                node.child_by_field_name("left")
                    .ok_or_else(|| anyhow!("missing left operand"))?,
                source,
            )?;
            let right = ts_expr(
                node.child_by_field_name("right")
                    .ok_or_else(|| anyhow!("missing right operand"))?,
                source,
            )?;
            let op = node
                .child_by_field_name("operator")
                .ok_or_else(|| anyhow!("missing operator"))?
                .utf8_text(source.as_bytes())?;
            binary(op, left, right)
        }
        "call_expression" => {
            let func = node
                .child_by_field_name("function")
                .ok_or_else(|| anyhow!("missing callee"))?;
            let name = func.utf8_text(source.as_bytes())?;
            let args = node
                .child_by_field_name("arguments")
                .ok_or_else(|| anyhow!("missing arguments"))?;
            call_expr(name, args, source, false)
        }
        other => Err(anyhow!("unsupported TypeScript expression {other}")),
    }
}

fn call_expr(name: &str, args: Node, source: &str, python: bool) -> Result<Expr> {
    let mut values = Vec::new();
    let mut cursor = args.walk();
    for child in args.named_children(&mut cursor) {
        values.push(if python {
            python_expr(child, source)?
        } else {
            ts_expr(child, source)?
        });
    }
    match name {
        "round" | "Math.round" if !values.is_empty() => {
            let digits = if values.len() > 1 {
                match &values[1] {
                    Expr::Num(text) => text.parse().unwrap_or(0),
                    _ => 0,
                }
            } else {
                0
            };
            Ok(Expr::Round {
                value: Box::new(values.remove(0)),
                digits,
            })
        }
        "int" | "Math.trunc" if values.len() == 1 => Ok(Expr::Trunc(Box::new(values.remove(0)))),
        other => Err(anyhow!("unsupported call {other}")),
    }
}

fn binary(op: &str, left: Expr, right: Expr) -> Result<Expr> {
    match op {
        "+" => Ok(Expr::Add(Box::new(left), Box::new(right))),
        "-" => Ok(Expr::Sub(Box::new(left), Box::new(right))),
        "*" => Ok(Expr::Mul(Box::new(left), Box::new(right))),
        "/" => Ok(Expr::Div(Box::new(left), Box::new(right))),
        other => Err(anyhow!("unsupported operator {other}")),
    }
}
