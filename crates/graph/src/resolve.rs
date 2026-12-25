use crate::model::{CallEdge, PendingCall, Symbol};

pub fn resolve_calls(symbols: &[Symbol], calls: &[PendingCall]) -> Vec<CallEdge> {
    let mut edges = Vec::new();
    for call in calls {
        if let Some(target) = resolve_one(symbols, call) {
            if target.id != call.caller_id {
                edges.push(CallEdge {
                    caller: call.caller_id.clone(),
                    callee: target.id.clone(),
                });
            }
        }
    }
    edges.sort_by(|a, b| a.caller.cmp(&b.caller).then(a.callee.cmp(&b.callee)));
    edges.dedup();
    edges
}

fn resolve_one<'a>(symbols: &'a [Symbol], call: &PendingCall) -> Option<&'a Symbol> {
    let matches: Vec<&Symbol> = symbols
        .iter()
        .filter(|symbol| symbol.name == call.callee_name)
        .collect();
    if matches.is_empty() {
        return None;
    }
    if let Some(same_file) = matches
        .iter()
        .find(|symbol| symbol.file == call.caller_file)
    {
        return Some(*same_file);
    }
    if matches.len() == 1 {
        return Some(matches[0]);
    }
    matches.into_iter().min_by_key(|symbol| symbol.file.len())
}
