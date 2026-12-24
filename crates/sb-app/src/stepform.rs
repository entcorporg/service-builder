//! Forms for the steps of a flow, derived from the JSON Schema of the project, so that a new kind of step (or a new
//! field) shows up in every client without code of its own. Pure data: no window involved.
//!
//! Every field is edited as text. Expressions use a compact syntax:
//!
//! ```text
//! input.order_id      a variable or a field of one        "paid"  42  true  null   a literal (JSON)
//! now                 the current time                    rust: code              Rust, inserted verbatim
//! add(input.qty, 1)   an operation (`concat`, `default`...)   template("Order {input.id}")   a text with values
//! ```
//!
//! A list of assignments is one `field = expression` per line; a condition is `left op right` (`== != > >= < <=`),
//! `x is present`, `x is absent`, `x is empty`, `x in [1, 2]`, a yes/no operation (`contains(a, "x")`), these joined by
//! `and`, `or`, `not` and parentheses, or `rust: code`; a list of words is comma separated; anything more structured
//! is shown as JSON.

use std::sync::OnceLock;

use sb_model::{Step, json_schema};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text,
    Number,
    Bool,
    /// One of these words.
    Choice(Vec<String>),
    /// A scalar type or the name of a message: the client lists the messages.
    Type,
    Expr,
    Condition,
    /// `field = expression`, one per line.
    Assignments,
    /// Words separated by commas.
    Words,
    /// Anything else, as JSON.
    Json,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub key: String,
    pub kind: Kind,
    /// Absent is allowed: an empty text leaves the field out.
    pub optional: bool,
    pub help: String,
}

pub const SCALARS: [&str; 9] = [
    "string",
    "bool",
    "int32",
    "int64",
    "float",
    "double",
    "bytes",
    "timestamp",
    "uuid",
];

fn schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(json_schema)
}

fn def(name: &str) -> Option<&'static Value> {
    schema().get("$defs")?.get(name)
}

fn ref_name(v: &Value) -> Option<&str> {
    v.get("$ref")?.as_str()?.rsplit('/').next()
}

fn variants() -> &'static Vec<Value> {
    static V: OnceLock<Vec<Value>> = OnceLock::new();
    V.get_or_init(|| {
        def("Step")
            .and_then(|s| s.get("oneOf"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    })
}

fn variant(kind: &str) -> Option<&'static Value> {
    variants()
        .iter()
        .find(|v| v["properties"]["type"]["const"] == kind)
}

/// The `type` of every step, in the order of the model.
pub fn kinds() -> Vec<String> {
    variants()
        .iter()
        .filter_map(|v| v["properties"]["type"]["const"].as_str().map(String::from))
        .collect()
}

fn is_null(v: &Value) -> bool {
    v.get("type").and_then(Value::as_str) == Some("null")
}

fn allows_null(ty: &Value) -> bool {
    ty.as_array()
        .is_some_and(|a| a.iter().any(|t| t.as_str() == Some("null")))
}

fn base_type(ty: &Value) -> Option<&str> {
    match ty {
        Value::String(s) => Some(s),
        Value::Array(a) => a.iter().filter_map(Value::as_str).find(|t| *t != "null"),
        _ => None,
    }
}

/// What a property is, as a form input: `(kind, optional by its type)`.
fn classify(prop: &Value) -> (Kind, bool) {
    if let Some(any) = prop.get("anyOf").and_then(Value::as_array) {
        let inner: Vec<&Value> = any.iter().filter(|v| !is_null(v)).collect();
        if let [one] = inner.as_slice() {
            let (kind, _) = classify(one);
            return (kind, true);
        }
        return (Kind::Json, true);
    }
    if let Some(name) = ref_name(prop) {
        return (
            match name {
                "Expr" => Kind::Expr,
                "Condition" => Kind::Condition,
                "FieldType" => Kind::Type,
                other => match def(other)
                    .and_then(|d| d.get("enum"))
                    .and_then(Value::as_array)
                {
                    Some(words) => Kind::Choice(
                        words
                            .iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect(),
                    ),
                    None => Kind::Json,
                },
            },
            false,
        );
    }
    let ty = prop.get("type").unwrap_or(&Value::Null);
    let optional = allows_null(ty);
    let kind = match base_type(ty) {
        Some("string") => Kind::Text,
        Some("integer") => Kind::Number,
        Some("boolean") => Kind::Bool,
        Some("array") => match prop.get("items") {
            Some(i) if ref_name(i) == Some("Assignment") => Kind::Assignments,
            Some(i) if i.get("type").and_then(Value::as_str) == Some("string") => Kind::Words,
            Some(i)
                if ref_name(i).is_some_and(|n| def(n).is_some_and(|d| d.get("enum").is_some())) =>
            {
                Kind::Words
            }
            _ => Kind::Json,
        },
        _ => Kind::Json,
    };
    (kind, optional)
}

/// The fields a form shows for a kind of step: all but the id and the nested steps of a branch.
pub fn specs(kind: &str) -> Vec<Spec> {
    let Some(v) = variant(kind) else {
        return vec![];
    };
    let required: Vec<&str> = v["required"]
        .as_array()
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(props) = v["properties"].as_object() else {
        return vec![];
    };
    props
        .iter()
        .filter(|(k, p)| {
            !matches!(k.as_str(), "type" | "id")
                && p.get("items").and_then(ref_name) != Some("Step")
        })
        .map(|(key, prop)| {
            let (kind, nullable) = classify(prop);
            Spec {
                optional: nullable || !required.contains(&key.as_str()),
                help: prop
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                key: key.clone(),
                kind,
            }
        })
        .collect()
}

// ---- text <-> JSON ----

/// An expression as text. Inside an operation, Rust code and templates are written as calls (`rust("code")`,
/// `template("text {x}")`) so that their commas and parentheses cannot be mistaken for the structure.
pub fn expr_to_text(expr: &Value) -> String {
    expr_text(expr, false)
}

fn json_text(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

fn expr_text(expr: &Value, nested: bool) -> String {
    match expr["kind"].as_str() {
        // A field still to choose is written `?`: an empty text would not read back, and the editor could then
        // never show an operation whose operands are not chosen yet.
        Some("path") => match expr["path"].as_str().unwrap_or_default() {
            "" => UNSET.to_string(),
            path => path.to_string(),
        },
        Some("literal") => expr["value"].to_string(),
        Some("raw") => {
            let code = expr["code"].as_str().unwrap_or_default();
            if nested {
                format!("rust({})", json_text(code))
            } else {
                format!("rust: {code}")
            }
        }
        Some("now") => "now".into(),
        Some("template") => format!(
            "template({})",
            json_text(expr["template"].as_str().unwrap_or_default())
        ),
        // `object(Schema, field = value, ...)`
        Some("object") => {
            let mut parts = vec![expr["schema"].as_str().unwrap_or_default().to_string()];
            parts.extend(expr["fields"].as_array().into_iter().flatten().map(|a| {
                format!(
                    "{} = {}",
                    a["field"].as_str().unwrap_or_default(),
                    expr_text(&a["value"], true)
                )
            }));
            format!("object({})", parts.join(", "))
        }
        Some("call") => {
            let args: Vec<String> = expr["args"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| expr_text(a, true))
                .collect();
            format!(
                "{}({})",
                expr["func"].as_str().unwrap_or_default(),
                args.join(", ")
            )
        }
        _ => String::new(),
    }
}

/// Splits at the commas that are not inside a quoted text, parentheses or brackets.
fn split_top_commas(text: &str) -> Vec<&str> {
    let mut parts = vec![];
    let (mut depth, mut start) = (0i32, 0);
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in text.char_indices() {
        if quoted {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

/// `name(args)`: the name and what is between the outer parentheses.
fn as_call(t: &str) -> Option<(&str, &str)> {
    let open = t.find('(')?;
    let name = &t[..open];
    if !name.chars().next()?.is_ascii_alphabetic()
        || !name.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let inner = t[open + 1..].strip_suffix(')')?;
    // The closing parenthesis must be the one of the opening one: `f(a) + g(b)` is not a call.
    let (mut depth, mut quoted, mut escaped) = (0i32, false, false);
    for c in inner.chars() {
        if quoted {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some((name, inner))
}

/// How a field that is still to choose is written (see `expr_text`). The project then says which one is missing
/// (`E_UNKNOWN_PATH`), instead of the edit being refused.
const UNSET: &str = "?";

pub fn parse_expr(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("expression vide".into());
    }
    if t == UNSET {
        return Ok(json!({"kind": "path", "path": ""}));
    }
    if let Some(code) = t.strip_prefix("rust:") {
        return Ok(json!({"kind": "raw", "code": code.trim()}));
    }
    if let Some(template) = t.strip_prefix("template:") {
        return Ok(json!({"kind": "template", "template": template.trim()}));
    }
    if t == "now" {
        return Ok(json!({"kind": "now"}));
    }
    if let Some((name, inner)) = as_call(t) {
        let text_arg = || -> Result<String, String> {
            match serde_json::from_str::<Value>(inner.trim()) {
                Ok(Value::String(s)) => Ok(s),
                _ => Err(format!("`{name}(\"…\")` attend un texte entre guillemets")),
            }
        };
        match name {
            "rust" => return Ok(json!({"kind": "raw", "code": text_arg()?})),
            "template" => return Ok(json!({"kind": "template", "template": text_arg()?})),
            "object" => {
                let mut parts = split_top_commas(inner).into_iter();
                let schema = parts.next().unwrap_or_default().trim();
                if schema.is_empty()
                    || !schema
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return Err(
                        "`object(Schéma, champ = valeur, …)` attend d'abord le nom du schéma"
                            .into(),
                    );
                }
                let mut fields = vec![];
                for part in parts {
                    let (field, value) = part.split_once('=').ok_or_else(|| {
                        format!(
                            "« {} » : un champ d'objet s'écrit `champ = valeur`",
                            part.trim()
                        )
                    })?;
                    fields.push(json!({"field": field.trim(), "value": parse_expr(value)?}));
                }
                return Ok(json!({"kind": "object", "schema": schema, "fields": fields}));
            }
            _ => {}
        }
        let func = sb_model::Func::from_name(name).ok_or_else(|| {
            format!("« {name} » n'est pas une opération (concat, add, default, listLength…)")
        })?;
        let args = if inner.trim().is_empty() {
            vec![]
        } else {
            split_top_commas(inner)
                .into_iter()
                .map(parse_expr)
                .collect::<Result<Vec<_>, _>>()?
        };
        return Ok(json!({"kind": "call", "func": func.name(), "args": args}));
    }
    if let Ok(value) = serde_json::from_str::<Value>(t) {
        return Ok(json!({"kind": "literal", "value": value}));
    }
    let valid = t
        .split('.')
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    if valid {
        Ok(json!({"kind": "path", "path": t}))
    } else {
        Err(format!(
            "« {t} » n'est ni une variable (a.b), ni un littéral JSON (\"texte\", 42), ni une opération `add(a, 1)`, ni `rust: code`"
        ))
    }
}

/// Splits `left op right` at the first comparison operator that is outside a quoted text, parentheses and brackets.
fn split_comparison(text: &str) -> Option<(&str, &str, &str)> {
    const OPS: [&str; 6] = ["==", "!=", ">=", "<=", ">", "<"];
    let mut quoted = false;
    let mut escaped = false;
    let mut depth = 0i32;
    for (i, c) in text.char_indices() {
        if quoted {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                continue;
            }
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0
            && let Some(op) = OPS.iter().find(|op| text[i..].starts_with(**op))
        {
            return Some((&text[..i], op, &text[i + op.len()..]));
        }
    }
    None
}

fn op_word(op: &str) -> &'static str {
    match op {
        "==" => "eq",
        "!=" => "ne",
        ">=" => "ge",
        "<=" => "le",
        ">" => "gt",
        _ => "lt",
    }
}

fn op_symbol(word: &str) -> &'static str {
    match word {
        "eq" => "==",
        "ne" => "!=",
        "ge" => ">=",
        "le" => "<=",
        "gt" => ">",
        _ => "<",
    }
}

pub fn condition_to_text(c: &Value) -> String {
    condition_text(c, 0, false)
}

/// `level`: 0 anywhere, 1 inside an `or`, 2 inside an `and`, 3 after a `not` (what needs parentheses grows).
fn condition_text(c: &Value, level: u8, nested: bool) -> String {
    let e = |v: &Value| expr_text(v, true);
    let group = |word: &str, own: u8| {
        let parts: Vec<String> = c["conditions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| condition_text(x, own, true))
            .collect();
        match parts.len() {
            0 => {
                if word == "and" {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            1 => parts[0].clone(),
            _ => {
                let joined = parts.join(&format!(" {word} "));
                if level > own - 1 {
                    format!("({joined})")
                } else {
                    joined
                }
            }
        }
    };
    match c["kind"].as_str() {
        Some("compare") => format!(
            "{} {} {}",
            e(&c["left"]),
            op_symbol(c["op"].as_str().unwrap_or("eq")),
            e(&c["right"])
        ),
        Some("and") => group("and", 2),
        Some("or") => group("or", 1),
        Some("not") => format!("not {}", condition_text(&c["condition"], 3, true)),
        Some("present") => format!("{} is present", e(&c["value"])),
        Some("absent") => format!("{} is absent", e(&c["value"])),
        Some("empty") => format!("{} is empty", e(&c["value"])),
        Some("test") => e(&c["value"]),
        Some("in") => format!(
            "{} in [{}]",
            e(&c["value"]),
            c["values"]
                .as_array()
                .into_iter()
                .flatten()
                .map(e)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => {
            let code = c["code"].as_str().unwrap_or_default();
            if nested {
                format!("rust({})", json_text(code))
            } else {
                format!("rust: {code}")
            }
        }
    }
}

/// Splits at ` word ` (spaces around) outside quotes, parentheses and brackets.
fn split_word<'a>(text: &'a str, word: &str) -> Vec<&'a str> {
    let pat = format!(" {word} ");
    let mut parts = vec![];
    let (mut depth, mut start) = (0i32, 0);
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in text.char_indices() {
        if quoted {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && !quoted && text[i..].starts_with(&pat) && i >= start {
            parts.push(&text[start..i]);
            start = i + pat.len();
        }
    }
    parts.push(&text[start..]);
    parts
}

pub fn parse_condition(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if let Some(code) = t.strip_prefix("rust:") {
        return Ok(json!({"kind": "raw", "code": code.trim()}));
    }
    for (word, kind) in [("or", "or"), ("and", "and")] {
        let parts = split_word(t, word);
        if parts.len() > 1 {
            let conditions = parts
                .into_iter()
                .map(parse_condition)
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(json!({"kind": kind, "conditions": conditions}));
        }
    }
    if let Some(rest) = t.strip_prefix("not ") {
        return Ok(json!({"kind": "not", "condition": parse_condition(rest)?}));
    }
    // A group: `(a or b)`, but not `(a) == (b)`.
    if t.starts_with('(')
        && let Some((name, inner)) = as_call(&format!("g{t}"))
        && name == "g"
    {
        return parse_condition(inner);
    }
    if let Some((name, inner)) = as_call(t)
        && name == "rust"
        && let Ok(Value::String(code)) = serde_json::from_str::<Value>(inner.trim())
    {
        return Ok(json!({"kind": "raw", "code": code}));
    }
    for (suffix, kind) in [
        (" is present", "present"),
        (" is absent", "absent"),
        (" is empty", "empty"),
    ] {
        if let Some(value) = t.strip_suffix(suffix) {
            return Ok(json!({"kind": kind, "value": parse_expr(value)?}));
        }
    }
    if let Some((value, list)) = split_word(t, "in").split_first().and_then(|(v, rest)| {
        let list = rest.first()?.trim();
        let list = list.strip_prefix('[')?.strip_suffix(']')?;
        Some((*v, list))
    }) {
        let values = if list.trim().is_empty() {
            vec![]
        } else {
            split_top_commas(list)
                .into_iter()
                .map(parse_expr)
                .collect::<Result<Vec<_>, _>>()?
        };
        return Ok(json!({"kind": "in", "value": parse_expr(value)?, "values": values}));
    }
    match split_comparison(t) {
        Some((left, op, right)) => Ok(json!({
            "kind": "compare",
            "left": parse_expr(left)?,
            "op": op_word(op),
            "right": parse_expr(right)?,
        })),
        None => parse_expr(t).map(|value| json!({"kind": "test", "value": value})).map_err(|_| {
            "une condition s'écrit `gauche == droite` (== != > >= < <=), `x is present`, `x in [1, 2]`, `a and b`, `not a` ou `rust: code`".to_string()
        }),
    }
}

pub fn assignments_to_text(list: &Value) -> String {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            format!(
                "{} = {}",
                a["field"].as_str().unwrap_or_default(),
                expr_to_text(&a["value"])
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_assignments(text: &str) -> Result<Value, String> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let (field, value) = line
                .split_once('=')
                .ok_or_else(|| format!("« {line} » : écrivez `champ = expression`"))?;
            Ok(json!({"field": field.trim(), "value": parse_expr(value)?}))
        })
        .collect::<Result<Vec<_>, String>>()
        .map(Value::Array)
}

fn type_to_text(t: &Value) -> String {
    match t["kind"].as_str() {
        Some("message") => t["name"].as_str().unwrap_or_default().to_string(),
        Some(k) => k.to_string(),
        None => String::new(),
    }
}

fn parse_type(text: &str) -> Value {
    if SCALARS.contains(&text) {
        json!({"kind": text})
    } else {
        json!({"kind": "message", "name": text})
    }
}

fn to_text(spec: &Spec, v: Option<&Value>) -> String {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return String::new();
    };
    match &spec.kind {
        Kind::Text | Kind::Choice(_) => v.as_str().unwrap_or_default().to_string(),
        Kind::Number | Kind::Bool => v.to_string(),
        Kind::Type => type_to_text(v),
        Kind::Expr => expr_to_text(v),
        Kind::Condition => condition_to_text(v),
        Kind::Assignments => assignments_to_text(v),
        Kind::Words => v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        Kind::Json => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

fn from_text(spec: &Spec, text: &str) -> Result<Option<Value>, String> {
    let t = text.trim();
    if t.is_empty()
        && !matches!(
            spec.kind,
            Kind::Text | Kind::Assignments | Kind::Words | Kind::Bool
        )
    {
        return if spec.optional {
            Ok(None)
        } else {
            Err("obligatoire".into())
        };
    }
    Ok(Some(match &spec.kind {
        Kind::Text if t.is_empty() && spec.optional => return Ok(None),
        Kind::Text => Value::String(text.trim_end_matches('\n').to_string()),
        Kind::Choice(words) => {
            if !words.iter().any(|w| w == t) {
                return Err(format!("attendu : {}", words.join(", ")));
            }
            Value::String(t.into())
        }
        Kind::Number => t
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| "un nombre entier est attendu".to_string())?,
        Kind::Bool => Value::Bool(t == "true"),
        Kind::Type => parse_type(t),
        Kind::Expr => parse_expr(t)?,
        Kind::Condition => parse_condition(t)?,
        Kind::Assignments => parse_assignments(t)?,
        Kind::Words => Value::Array(
            t.split(',')
                .map(str::trim)
                .filter(|w| !w.is_empty())
                .map(|w| Value::String(w.into()))
                .collect(),
        ),
        Kind::Json => serde_json::from_str(t).map_err(|e| format!("JSON invalide : {e}"))?,
    }))
}

/// The text of every field of `step`, in the order of [`specs`].
pub fn to_texts(step: &Step) -> Vec<(Spec, String)> {
    let value = serde_json::to_value(step).unwrap_or(Value::Null);
    let kind = value["type"].as_str().unwrap_or_default().to_string();
    specs(&kind)
        .into_iter()
        .map(|s| {
            let text = to_text(&s, value.get(&s.key));
            (s, text)
        })
        .collect()
}

/// `step` with its fields replaced by `texts` (in the order of [`specs`]); its id and nested steps are kept.
pub fn from_texts(step: &Step, texts: &[String]) -> Result<Step, String> {
    let mut object = match serde_json::to_value(step) {
        Ok(Value::Object(o)) => o,
        _ => return Err("étape illisible".into()),
    };
    let kind = object["type"].as_str().unwrap_or_default().to_string();
    for (spec, text) in specs(&kind).iter().zip(texts) {
        match from_text(spec, text).map_err(|e| format!("{} : {e}", spec.key))? {
            Some(v) => {
                object.insert(spec.key.clone(), v);
            }
            None => {
                object.remove(&spec.key);
            }
        }
    }
    serde_json::from_value(Value::Object(object)).map_err(|e| format!("étape invalide : {e}"))
}

/// A step of this kind with every field empty or neutral, to be filled in by its form.
pub fn blank(kind: &str, id: &str) -> Result<Step, String> {
    let mut object = Map::new();
    object.insert("type".into(), kind.into());
    object.insert("id".into(), id.into());
    for spec in specs(kind) {
        let neutral = match &spec.kind {
            Kind::Text => json!(""),
            Kind::Number => json!(0),
            Kind::Bool => json!(false),
            Kind::Choice(words) => json!(words.first().cloned().unwrap_or_default()),
            Kind::Type => json!({"kind": "string"}),
            Kind::Expr => json!({"kind": "path", "path": ""}),
            Kind::Condition => json!({"kind": "raw", "code": ""}),
            Kind::Assignments | Kind::Words => json!([]),
            Kind::Json => variant(kind)
                .and_then(|v| v["properties"].get(&spec.key))
                .map_or(Value::Null, neutral_json),
        };
        if !(spec.optional && matches!(spec.kind, Kind::Expr | Kind::Json | Kind::Type)) {
            object.insert(spec.key.clone(), neutral);
        }
    }
    // Fields that have a default value in the model (`default` in the schema) are better left to it.
    if let Some(props) = variant(kind).and_then(|v| v["properties"].as_object()) {
        for (key, prop) in props {
            if let Some(d) = prop.get("default").filter(|d| !d.is_null()) {
                object.insert(key.clone(), d.clone());
            }
        }
    }
    serde_json::from_value(Value::Object(object)).map_err(|e| format!("étape {kind} : {e}"))
}

/// The smallest value that fits a schema: the first variant of an enum of objects, empty texts and lists.
fn neutral_json(schema: &Value) -> Value {
    let resolved = ref_name(schema).and_then(def).unwrap_or(schema);
    let object = resolved
        .get("oneOf")
        .and_then(|v| v.get(0))
        .unwrap_or(resolved);
    let Some(props) = object.get("properties").and_then(Value::as_object) else {
        return Value::Null;
    };
    props
        .iter()
        .map(|(k, p)| {
            let v = if let Some(c) = p.get("const") {
                c.clone()
            } else {
                match base_type(p.get("type").unwrap_or(&Value::Null)) {
                    Some("string") => json!(""),
                    Some("integer") => json!(0),
                    Some("boolean") => json!(false),
                    Some("array") => json!([]),
                    _ => neutral_json(p),
                }
            };
            (k.clone(), v)
        })
        .collect::<Map<_, _>>()
        .into()
}

/// One line that tells a step apart in a list.
pub fn summary(step: &Step) -> String {
    let value = serde_json::to_value(step).unwrap_or(Value::Null);
    let kind = value["type"].as_str().unwrap_or_default();
    let details: Vec<String> = to_texts(step)
        .into_iter()
        .filter(|(s, t)| !t.is_empty() && !matches!(s.kind, Kind::Json | Kind::Bool))
        .take(3)
        .map(|(s, t)| {
            let one_line = t.replace('\n', " ; ");
            let short: String = one_line.chars().take(48).collect();
            format!("{}: {short}", s.key)
        })
        .collect();
    format!("{kind}  {}", details.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_model::{Project, sample};

    fn every_step(p: &Project) -> Vec<Step> {
        let mut all = vec![];
        let mut take = |steps: &Vec<Step>| {
            for s in steps {
                s.walk(&mut |s| all.push(s.clone()));
            }
        };
        for svc in &p.services {
            svc.rpcs.iter().for_each(|r| take(&r.steps));
            svc.routes.iter().for_each(|r| take(&r.steps));
            svc.consumers.iter().for_each(|r| take(&r.steps));
            svc.jobs.iter().for_each(|r| take(&r.steps));
        }
        all
    }

    #[test]
    fn every_step_of_the_samples_survives_its_form() {
        let mut n = 0;
        for p in [sample::orders(), sample::showcase()] {
            for step in every_step(&p) {
                let texts: Vec<String> = to_texts(&step).into_iter().map(|(_, t)| t).collect();
                let back = from_texts(&step, &texts)
                    .unwrap_or_else(|e| panic!("{step:?}: {e}\ntexts: {texts:?}"));
                assert_eq!(back, step, "texts: {texts:?}");
                n += 1;
            }
        }
        assert!(n > 20, "the samples exercise many steps ({n})");
    }

    #[test]
    fn an_object_is_written_as_its_schema_and_its_fields() {
        let text = r#"object(PageInfo, number = number, total_pages = pageCount(total, size), label = template("p. {number}, {size}"))"#;
        let expr = parse_expr(text).unwrap();
        assert_eq!(expr["kind"], "object");
        assert_eq!(expr["schema"], "PageInfo");
        assert_eq!(expr["fields"][1]["field"], "total_pages");
        assert_eq!(expr["fields"][1]["value"]["func"], "pageCount");
        assert_eq!(
            expr["fields"][2]["value"]["template"],
            "p. {number}, {size}"
        );
        assert_eq!(expr_to_text(&expr), text);
        // Nested, and empty.
        let text = "object(Outer, inner = object(Inner, a = 1), other = object(Inner))";
        assert_eq!(expr_to_text(&parse_expr(text).unwrap()), text);
        assert!(parse_expr("object()").is_err());
        assert!(parse_expr("object(PageInfo, number)").is_err());
    }

    #[test]
    fn the_error_code_of_a_fail_survives_its_form() {
        let step = Step::Fail {
            id: "f1".into(),
            status: 409,
            message: "plus de stock".into(),
            code: Some("STOCK_INSUFFISANT".into()),
            params: vec![],
            retry_after: None,
            publish: None,
            metric: None,
        };
        let mut texts: Vec<String> = to_texts(&step).into_iter().map(|(_, t)| t).collect();
        assert_eq!(from_texts(&step, &texts).unwrap(), step);
        // Edited from the form: the code is replaced, then emptied.
        let at = to_texts(&step)
            .iter()
            .position(|(s, _)| s.key == "code")
            .expect("a fail shows its code");
        texts[at] = "STOCK_EPUISE".into();
        let Step::Fail { code, .. } = from_texts(&step, &texts).unwrap() else {
            panic!("still a fail")
        };
        assert_eq!(code.as_deref(), Some("STOCK_EPUISE"));
        texts[at] = String::new();
        let Step::Fail { code, .. } = from_texts(&step, &texts).unwrap() else {
            panic!("still a fail")
        };
        assert_eq!(code, None);
    }

    #[test]
    fn every_kind_has_a_blank_step() {
        let all = kinds();
        assert!(all.len() > 30);
        for kind in all {
            let step = blank(&kind, "x1").unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(step.id(), "x1");
            // And its form reads back what it shows.
            let texts: Vec<String> = to_texts(&step).into_iter().map(|(_, t)| t).collect();
            let _ = from_texts(&step, &texts);
        }
    }

    #[test]
    fn expressions_have_a_short_syntax() {
        assert_eq!(
            parse_expr("input.id").unwrap(),
            json!({"kind":"path","path":"input.id"})
        );
        assert_eq!(
            parse_expr("\"paid\"").unwrap(),
            json!({"kind":"literal","value":"paid"})
        );
        assert_eq!(
            parse_expr("42").unwrap(),
            json!({"kind":"literal","value":42})
        );
        assert_eq!(parse_expr("now").unwrap(), json!({"kind":"now"}));
        assert_eq!(
            parse_expr("rust: a + 1").unwrap(),
            json!({"kind":"raw","code":"a + 1"})
        );
        assert!(parse_expr("").is_err());
        assert!(parse_expr("a b").is_err());
        // An operation whose operands are not chosen yet is kept as it is: the editor builds it step by step.
        let unset = json!({"kind": "path", "path": ""});
        assert_eq!(expr_to_text(&unset), "?");
        assert_eq!(parse_expr("?").unwrap(), unset);
        let call = json!({"kind": "call", "func": "add", "args": [unset, {"kind": "literal", "value": 1}]});
        assert_eq!(expr_to_text(&call), "add(?, 1)");
        assert_eq!(parse_expr("add(?, 1)").unwrap(), call);
        // Through the form of a step, as the window does: picking « Opération » on a value is kept, not refused.
        let step = blank("let", "l1").unwrap();
        let mut texts: Vec<String> = to_texts(&step).into_iter().map(|(_, t)| t).collect();
        let at = specs("let").iter().position(|s| s.key == "value").unwrap();
        texts[at] = expr_to_text(&call);
        let built = from_texts(&step, &texts).unwrap();
        assert_eq!(serde_json::to_value(&built).unwrap()["value"], call);
        let again: Vec<String> = to_texts(&built).into_iter().map(|(_, t)| t).collect();
        assert_eq!(from_texts(&built, &again).unwrap(), built);
    }

    #[test]
    fn conditions_ignore_operators_inside_texts() {
        let c = parse_condition("input.state == \"a>=b\"").unwrap();
        assert_eq!(c["op"], "eq");
        assert_eq!(c["right"], json!({"kind":"literal","value":"a>=b"}));
        assert_eq!(condition_to_text(&c), "input.state == \"a>=b\"");
        assert!(parse_condition("nothing to compare").is_err());
    }

    #[test]
    fn operations_and_templates_round_trip() {
        for text in [
            "add(input.qty, 1)",
            "default(input.note, \"none\")",
            "concat(\"a, b\", lower(input.name), template(\"x {input.id}\"))",
            "listLength(split(input.csv, \",\"))",
            "newUuid()",
            "add(rust(\"a(1, 2)\"), 2)",
        ] {
            let v = parse_expr(text).unwrap();
            assert_eq!(expr_to_text(&v), text, "{v}");
        }
        assert!(parse_expr("nope(1)").is_err());
        assert_eq!(
            parse_expr("template: Hi {a}").unwrap(),
            json!({"kind":"template","template":"Hi {a}"})
        );
    }

    #[test]
    fn conditions_combine_with_and_or_not() {
        for text in [
            "input.a is present and input.b > 3",
            "(input.a == 1 or input.b == 2) and not input.c is empty",
            "not (input.a == 1 and input.b == 2)",
            "input.state in [\"a\", \"b or c\"]",
            "contains(input.name, \"x\") or input.note is absent",
            "rust: a || b",
        ] {
            let v = parse_condition(text).unwrap();
            assert_eq!(condition_to_text(&v), text, "{v}");
        }
        let v = parse_condition("a.x == 1 or a.y == 2 and a.z == 3").unwrap();
        assert_eq!(v["kind"], "or");
        assert_eq!(v["conditions"][1]["kind"], "and");
        assert_eq!(parse_condition("(a.x == 1)").unwrap()["kind"], "compare");
    }

    #[test]
    fn a_wrong_text_names_the_field() {
        let step = blank("log", "x1").unwrap();
        let err = from_texts(&step, &["fatal".into(), "hello".into()]).unwrap_err();
        assert!(err.contains("level"), "{err}");
    }

    #[test]
    fn nested_steps_are_not_part_of_the_form() {
        let keys: Vec<String> = specs("branch").into_iter().map(|s| s.key).collect();
        assert_eq!(keys, vec!["condition", "metric"]);
        let keys: Vec<String> = specs("forEach").into_iter().map(|s| s.key).collect();
        assert_eq!(keys, vec!["item", "list", "metric"]);
    }

    #[test]
    fn the_name_a_step_is_measured_under_is_typed_in_its_form_and_left_empty_for_none() {
        let step = blank("hashPassword", "h1").unwrap();
        assert_eq!(step.metric(), None);
        let texts = to_texts(&step);
        let at = texts.iter().position(|(s, _)| s.key == "metric").unwrap();
        assert_eq!(texts[at].1, "");
        let mut typed: Vec<String> = texts.iter().map(|(_, t)| t.clone()).collect();
        typed[at] = "hash_password".into();
        let named = from_texts(&step, &typed).unwrap();
        assert_eq!(named.metric(), Some("hash_password"));
        typed[at] = String::new();
        let plain = from_texts(&named, &typed).unwrap();
        assert_eq!(plain.metric(), None);
        assert!(
            serde_json::to_value(&plain)
                .unwrap()
                .get("metric")
                .is_none()
        );
        // An `include` stands for other steps: it has no measure of its own.
        assert!(!specs("include").iter().any(|s| s.key == "metric"));
    }
}
