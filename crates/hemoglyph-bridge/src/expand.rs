//! Inline parameterized views and slots in `MirProgram` before `StoreSession` evaluation.
//!
//! Grapheme's compiler emits `view` parameters, slot holes (`$slot`), and slot
//! fillers (`$fills`) in MIR. Expanding them here lets `StoreSession` evaluate
//! reusable parameterized components (e.g. `LinkList`, `PageSection`, `DocNavSection`)
//! without modifying Grapheme upstream.

use std::collections::HashMap;

use grapheme_artifact::mir::{MirProgram, MirView, MirViewNode};
use serde_json::{Map, Value as JsonValue};

const MAX_EXPAND_DEPTH: usize = 64;

pub fn expand_views(mir: &mut MirProgram) {
    let originals: HashMap<String, MirView> = mir
        .views
        .iter()
        .map(|view| (view.name.clone(), view.clone()))
        .collect();
    let env = HashMap::new();
    for view in &mut mir.views {
        view.root = expand_node(&view.root, &originals, &env, 0);
    }
}

fn expand_node(
    node: &MirViewNode,
    views: &HashMap<String, MirView>,
    env: &HashMap<String, JsonValue>,
    depth: usize,
) -> MirViewNode {
    if node.view.is_some() && needs_inline(node, views) {
        return expand_call(node, views, env, depth);
    }
    let mut node = node.clone();
    node.props = subst_map(&node.props, env);
    if let Some(when) = node.when.take() {
        node.when = Some(subst(&when, env));
    }
    for binding in node.events.values_mut() {
        for value in binding.args.values_mut() {
            *value = subst(value, env);
        }
    }
    if let Some(repeat) = node.repeat.as_mut() {
        repeat.source = subst(&repeat.source, env);
        repeat.key = subst(&repeat.key, env);
        let mut body_env = env.clone();
        body_env.remove(&repeat.item);
        if let Some(index) = &repeat.index {
            body_env.remove(index);
        }
        node.children = node
            .children
            .iter()
            .map(|child| expand_node(child, views, &body_env, depth))
            .collect();
    } else {
        node.children = node
            .children
            .iter()
            .map(|child| expand_node(child, views, env, depth))
            .collect();
    }
    node.else_children = node
        .else_children
        .iter()
        .map(|child| expand_node(child, views, env, depth))
        .collect();
    node
}

fn needs_inline(node: &MirViewNode, views: &HashMap<String, MirView>) -> bool {
    let Some(name) = node.view.as_deref() else {
        return false;
    };
    let Some(callee) = views.get(name) else {
        return false;
    };
    !callee.params.is_empty()
        || !callee.slots.is_empty()
        || !node.props.is_empty()
        || !node.children.is_empty()
}

fn expand_call(
    call: &MirViewNode,
    views: &HashMap<String, MirView>,
    env: &HashMap<String, JsonValue>,
    depth: usize,
) -> MirViewNode {
    let Some(name) = call.view.as_deref() else {
        return call.clone();
    };
    if depth >= MAX_EXPAND_DEPTH {
        return call.clone();
    }
    let Some(callee) = views.get(name) else {
        return call.clone();
    };
    let mut args = subst_map(&call.props, env);
    for param in &callee.params {
        if !args.contains_key(&param.name)
            && let Some(default) = &param.default
        {
            args.insert(param.name.clone(), subst(default, env));
        }
    }
    let inner: HashMap<String, JsonValue> = args.into_iter().collect();
    let mut fillers = HashMap::new();
    for child in &call.children {
        let expanded = expand_node(child, views, env, depth + 1);
        if let Some(slot) = expanded.fills.clone() {
            fillers.insert(slot, expanded);
        }
    }
    let root_key = callee.root.key.clone();
    let mut body = expand_node(&callee.root, views, &inner, depth + 1);
    body = splice(body, &fillers);
    rebase(&mut body, &root_key, &call.key);
    body.fills = call.fills.clone();
    body.slot = None;
    body
}

fn splice(node: MirViewNode, fillers: &HashMap<String, MirViewNode>) -> MirViewNode {
    if let Some(name) = node.slot.clone()
        && let Some(filler) = fillers.get(&name)
    {
        let mut filler = filler.clone();
        let from = filler.key.clone();
        rebase(&mut filler, &from, &node.key);
        filler.fills = None;
        filler.slot = None;
        return filler;
    }
    let mut node = node;
    node.children = node
        .children
        .into_iter()
        .map(|child| splice(child, fillers))
        .collect();
    node.else_children = node
        .else_children
        .into_iter()
        .map(|child| splice(child, fillers))
        .collect();
    node
}

fn rebase(node: &mut MirViewNode, from: &str, to: &str) {
    node.key = rebase_key(&node.key, from, to);
    for child in node
        .children
        .iter_mut()
        .chain(node.else_children.iter_mut())
    {
        rebase(child, from, to);
    }
}

fn rebase_key(key: &str, from: &str, to: &str) -> String {
    if key == from {
        return to.to_string();
    }
    if let Some(rest) = key.strip_prefix(from)
        && rest.starts_with('/')
    {
        return format!("{to}{rest}");
    }
    key.to_string()
}

fn subst_map(
    props: &Map<String, JsonValue>,
    env: &HashMap<String, JsonValue>,
) -> Map<String, JsonValue> {
    props
        .iter()
        .map(|(name, value)| (name.clone(), subst(value, env)))
        .collect()
}

fn subst(value: &JsonValue, env: &HashMap<String, JsonValue>) -> JsonValue {
    match value {
        JsonValue::Object(map) => {
            if let Some(path) = var_path(map) {
                let (head, rest) = split_path(path);
                if let Some(arg) = env.get(head) {
                    return graft(arg, rest);
                }
            }
            let mut out = Map::new();
            for (name, child) in map {
                out.insert(name.clone(), subst(child, env));
            }
            JsonValue::Object(out)
        }
        JsonValue::Array(items) => {
            JsonValue::Array(items.iter().map(|item| subst(item, env)).collect())
        }
        JsonValue::String(text) if text.contains("{$") => {
            JsonValue::String(subst_string(text, env))
        }
        other => other.clone(),
    }
}

fn graft(arg: &JsonValue, rest: Option<&str>) -> JsonValue {
    let Some(rest) = rest else {
        return arg.clone();
    };
    if let Some(path) = arg.as_object().and_then(var_path) {
        let mut object = Map::new();
        object.insert(
            "$var".to_string(),
            JsonValue::from(format!("{path}.{rest}")),
        );
        return JsonValue::Object(object);
    }
    if let Some(object) = arg.as_object() {
        let (field, more) = split_path(rest);
        if let Some(child) = object.get(field) {
            return graft(child, more);
        }
    }
    arg.clone()
}

fn subst_string(text: &str, env: &HashMap<String, JsonValue>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(pos) = rest.find("{$") {
        out.push_str(&rest[..pos]);
        rest = &rest[pos + 2..];
        let end = rest.find('}').unwrap_or(rest.len());
        let path = &rest[..end];
        rest = rest.get(end + 1..).unwrap_or("");
        let (head, tail) = split_path(path);
        if let Some(arg) = env.get(head) {
            out.push_str(&display_value(&graft(arg, tail)));
        } else {
            out.push_str("{$");
            out.push_str(path);
            out.push('}');
        }
    }
    out.push_str(rest);
    out
}

fn display_value(value: &JsonValue) -> String {
    match value {
        JsonValue::String(text) => text.clone(),
        JsonValue::Number(number) => number.to_string(),
        JsonValue::Bool(flag) => flag.to_string(),
        JsonValue::Null => String::new(),
        JsonValue::Object(map) => {
            if let Some(path) = var_path(map) {
                format!("{{${path}}}")
            } else {
                value.to_string()
            }
        }
        other => other.to_string(),
    }
}

fn var_path(map: &Map<String, JsonValue>) -> Option<&str> {
    if map.len() != 1 {
        return None;
    }
    map.get("$var").and_then(JsonValue::as_str)
}

fn split_path(path: &str) -> (&str, Option<&str>) {
    match path.split_once('.') {
        Some((head, rest)) if !head.is_empty() && !rest.is_empty() => (head, Some(rest)),
        _ => (path, None),
    }
}
