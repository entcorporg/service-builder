//! What an agent does to a Service Builder project, without a window: find and load one, read it, edit it with
//! patches, validate it, read what it generates and store versions. The `sb` commands (see [`crate::cli`]) are the
//! only door to it.
//!
//! Nothing is held in memory between two commands: every one reads the project file and every edit writes it back,
//! so a command always sees what the desktop app saved and the app sees what the agent changed. The file is the one
//! given with `-p`, or the project loaded last (`sb use`, or the one the app has open).

use std::path::{Path, PathBuf};

use sb_model::{Project, Severity, has_errors};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{analyze, load_project, save_project};

/// The project the commands work on when none is given: the one loaded last, by `sb use` or by the app.
pub fn current() -> Result<PathBuf, String> {
    crate::store::Store::system()
        .local
        .state()
        .last_open()
        .map(|r| PathBuf::from(&r.path))
        .ok_or_else(|| {
            "no project is loaded: `sb projects`, then `sb use <id>` (or give a project file with -p)".to_string()
        })
}

/// A JSON file an agent prepared (operations, a value, a whole project).
pub fn read_json_file(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{path} is not valid JSON: {e}"))
}

/// Outline of the project: messages, topics, and for each service its RPCs, routes, tables, consumers and jobs,
/// with the id and type of each step.
pub fn describe(project: &Path) -> Result<String, String> {
    Ok(pretty(&outline(&load_project(project)?)))
}

/// The project as JSON, or the part a pointer designates (`/services/name=Orders/routes/name=get_order`).
pub fn get(project: &Path, pointer: Option<&str>) -> Result<String, String> {
    let project = load_project(project)?;
    match pointer {
        None | Some("") | Some("/") => Ok(pretty(&project)),
        Some(pointer) => {
            let mut document = serde_json::to_value(project).map_err(|e| e.to_string())?;
            Ok(pretty(&fetch(&mut document, pointer)?))
        }
    }
}

/// Applies the operations in order, validates the result once and saves it. Nothing is written if one fails or
/// the result is not a project.
pub fn patch(project: &Path, operations: &[Value]) -> Result<String, String> {
    let mut document = serde_json::to_value(load_project(project)?).map_err(|e| e.to_string())?;
    for (i, operation) in operations.iter().enumerate() {
        let mut operation = operation.clone();
        if let Some(path) = operation.get("value_path").and_then(Value::as_str) {
            let value = read_json_file(path).map_err(|e| format!("operation {i}: {e}"))?;
            operation["value"] = value;
        }
        apply_operation(&mut document, &operation).map_err(|e| format!("operation {i}: {e}"))?;
    }
    store(project, document)
}

/// Replaces the whole project, validates it and saves it.
pub fn set(project: &Path, document: Value) -> Result<String, String> {
    store(project, document)
}

/// The diagnostics of the saved project, and whether errors block the generation.
pub fn validate(project: &Path) -> Result<(String, bool), String> {
    let diagnostics = sb_codegen::diagnose(&load_project(project)?);
    Ok((report(&diagnostics), has_errors(&diagnostics)))
}

/// Paths of the files the project generates, one per line.
pub fn generated_files(project: &Path) -> Result<String, String> {
    Ok(generated(project)?
        .iter()
        .map(|f| f.path.as_str())
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Content of one generated file.
pub fn generated_file(project: &Path, wanted: &str) -> Result<String, String> {
    generated(project)?
        .into_iter()
        .find(|f| f.path == wanted)
        .map(|f| f.content)
        .ok_or_else(|| format!("no generated file {wanted}; see `sb files`"))
}

// ---- The projects of the store ----

/// The text of the date a project was saved, without the fraction of second: `2026-11-18T12:46:03Z`.
fn short_date(date: &str) -> String {
    match date.split_once('.') {
        Some((seconds, _)) => format!("{seconds}Z"),
        None => date.to_string(),
    }
}

/// The project a text designates: an id, an exact name, or the only one that holds the text.
fn resolve(store: &crate::store::Store, text: &str) -> Result<String, String> {
    let all = store.search("").projects;
    let wanted = text.trim().to_lowercase();
    if let Some(p) = all.iter().find(|p| p.id == wanted) {
        return Ok(p.id.clone());
    }
    let named: Vec<_> = all
        .iter()
        .filter(|p| p.name.to_lowercase() == wanted)
        .collect();
    if let [p] = named.as_slice() {
        return Ok(p.id.clone());
    }
    let partial: Vec<_> = all
        .iter()
        .filter(|p| p.id.contains(&wanted) || p.name.to_lowercase().contains(&wanted))
        .collect();
    match partial.as_slice() {
        [p] => Ok(p.id.clone()),
        [] => Err(format!("no project \"{text}\"; see `sb projects`")),
        many => Err(format!(
            "\"{text}\" matches {} projects ({}): give an id",
            many.len(),
            many.iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Makes a project the one the commands work on, and the one the window shows: from the S3 store into its working
/// copy, or the copy of this machine when it was never stored.
pub fn use_project(wanted: &str, version: Option<u32>, discard: bool) -> Result<String, String> {
    let store = crate::store::Store::system();
    let id = resolve(&store, wanted)?;
    let from = store.local.state().last;
    let pulled = store.pull(&id, version, discard)?;
    // One window shows it: the one that showed the project left (`Store::follows`).
    store.local.update_state(|s| s.switched(from, &pulled.id))?;
    // Whoever reads the file next gets it checked, and the answer tells what the agent now works on.
    let project = load_project(&pulled.path)?;
    let version = match pulled.version {
        Some(n) => format!("version {n}"),
        None => "the copy of this machine (never stored, or the store is out of reach)".to_string(),
    };
    Ok(format!(
        "loaded {} ({}), {version}, working copy {}\n{}",
        project.name,
        pulled.id,
        pulled.path.display(),
        summary(&sb_codegen::diagnose(&project))
    ))
}

pub fn versions(project: &Path) -> Result<String, String> {
    let store = crate::store::Store::system();
    let name = load_project(project)?.name;
    let id = store.id_of(project, &name);
    let versions = store.remote()?.versions(&id)?;
    if versions.is_empty() {
        return Ok(format!(
            "{id} has no stored version yet: `sb save` makes the first"
        ));
    }
    let list: Vec<Value> = versions
        .iter()
        .map(
            |v| json!({ "version": v.number, "savedAt": short_date(&v.saved_at), "bytes": v.size }),
        )
        .collect();
    Ok(format!("{id}\n{}", pretty(&list)))
}

pub fn save_version(project: &Path) -> Result<String, String> {
    let store = crate::store::Store::system();
    // What is kept must be a project this version of the app opens.
    load_project(project)?;
    let pushed = store.push_file(project)?;
    Ok(if pushed.created {
        format!("stored as version {}", pushed.version)
    } else {
        format!("nothing new: version {} is the same", pushed.version)
    })
}

pub fn schema(definition: Option<&str>) -> Result<String, String> {
    let schema = sb_model::json_schema();
    let definitions = schema
        .get("$defs")
        .and_then(Value::as_object)
        .ok_or("the schema has no definitions")?;
    let Some(name) = definition else {
        let listing: Vec<String> = definitions
            .iter()
            .map(
                |(name, d)| match d.get("description").and_then(Value::as_str) {
                    Some(text) => format!("{name}: {}", first_sentence(text)),
                    None => name.clone(),
                },
            )
            .collect();
        return Ok(format!(
            "Root: Project. `sb schema <name>` gives one of these with what it references:\n{}",
            listing.join("\n")
        ));
    };
    if !definitions.contains_key(name) {
        let known: Vec<&str> = definitions.keys().map(String::as_str).collect();
        return Err(format!("no definition {name}; known: {}", known.join(", ")));
    }
    // The definition, then everything it refers to (transitively), so it can be read on its own.
    let mut wanted = vec![name.to_string()];
    let mut at = 0;
    while at < wanted.len() {
        let mut found = Vec::new();
        collect_refs(&definitions[&wanted[at]], &mut found);
        for r in found {
            if !wanted.contains(&r) {
                wanted.push(r);
            }
        }
        at += 1;
    }
    let picked: serde_json::Map<String, Value> = wanted
        .iter()
        .map(|n| (n.clone(), definitions[n].clone()))
        .collect();
    Ok(pretty(&json!({ "definition": name, "$defs": picked })))
}

/// The first sentence of a doc comment, on one line.
fn first_sentence(text: &str) -> String {
    let paragraph = text.split("\n\n").next().unwrap_or("");
    let flat = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.find(". ") {
        Some(end) => flat[..=end].to_string(),
        None => flat,
    }
}

fn collect_refs(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                match (key.as_str(), v.as_str()) {
                    ("$ref", Some(target)) => {
                        if let Some(name) = target.strip_prefix("#/$defs/") {
                            into.push(name.to_string());
                        }
                    }
                    _ => collect_refs(v, into),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|v| collect_refs(v, into)),
        _ => {}
    }
}

fn pretty(value: &impl Serialize) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn generated(project: &Path) -> Result<Vec<sb_codegen::GeneratedFile>, String> {
    let analysis = analyze(&load_project(project)?);
    if analysis.files.is_empty() {
        return Err(format!(
            "the project has errors, nothing is generated:\n{}",
            report(&analysis.diagnostics)
        ));
    }
    Ok(analysis.files)
}

/// Checks that `document` is a project, saves it, and reports what the validator says about it.
fn store(project_file: &Path, document: Value) -> Result<String, String> {
    let mut project: Project = serde_json::from_value(document.clone())
        .map_err(|e| format!("not a valid project: {e}"))?;
    project.migrate();
    project.freeze_field_numbers();
    // A field this build does not know is dropped by the parse: say so instead of losing it silently.
    let mut dropped = Vec::new();
    if let Ok(kept) = serde_json::to_value(&project) {
        dropped_fields(&document, &kept, "", &mut dropped);
    }
    // What was already wrong before this edit is not news: only the difference is listed.
    let before = load_project(project_file)
        .map(|p| sb_codegen::diagnose(&p))
        .unwrap_or_default();
    save_project(project_file, &project)?;
    let mut text = format!(
        "saved {}\n{}",
        project_file.display(),
        report_change(&before, &sb_codegen::diagnose(&project))
    );
    if !dropped.is_empty() {
        text.push_str(&format!(
            "\nWARNING: {} field(s) are unknown to this Service Builder build and were NOT saved \
             (typo, or a build older than the feature; see `sb schema`): {}",
            dropped.len(),
            dropped.join(", ")
        ));
    }
    Ok(text)
}

/// Paths of the keys of `input` that `kept` (the project parsed and written again) no longer has.
/// A value that is empty or false is not reported: the file leaves such defaults out.
fn dropped_fields(input: &Value, kept: &Value, path: &str, out: &mut Vec<String>) {
    match (input, kept) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in a {
                let here = format!("{path}/{key}");
                match b.get(key) {
                    Some(other) => dropped_fields(value, other, &here, out),
                    None if is_default_value(value) => {}
                    None => out.push(here),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                dropped_fields(x, y, &format!("{path}/{i}"), out);
            }
        }
        _ => {}
    }
}

fn is_default_value(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty() || s == "json",
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

fn summary(diagnostics: &[sb_model::Diagnostic]) -> String {
    let count = |s| diagnostics.iter().filter(|d| d.severity == s).count();
    format!(
        "{} error(s), {} warning(s){}",
        count(Severity::Error),
        count(Severity::Warning),
        if has_errors(diagnostics) {
            ": code generation is blocked"
        } else {
            ""
        }
    )
}

fn line(d: &sb_model::Diagnostic) -> String {
    let level = if d.severity == Severity::Error {
        "error"
    } else {
        "warning"
    };
    format!("\n{level}[{}] {}: {}", d.code, d.path, d.message)
}

fn report(diagnostics: &[sb_model::Diagnostic]) -> String {
    let mut text = summary(diagnostics);
    for d in diagnostics {
        text.push_str(&line(d));
    }
    text
}

/// The diagnostics of `of` that `other` does not have, and how many it has in common. Two
/// diagnostics are the same when code and message are: the path moves when an item is inserted
/// before it, which is not a change.
fn unmatched<'a>(
    of: &'a [sb_model::Diagnostic],
    other: &[sb_model::Diagnostic],
) -> (Vec<&'a sb_model::Diagnostic>, usize) {
    let mut available: std::collections::HashMap<(&str, &str), usize> =
        std::collections::HashMap::new();
    for d in other {
        *available.entry((&d.code, &d.message)).or_default() += 1;
    }
    let mut missing = Vec::new();
    let mut shared = 0;
    for d in of {
        match available.get_mut(&(d.code.as_str(), d.message.as_str())) {
            Some(n) if *n > 0 => {
                *n -= 1;
                shared += 1;
            }
            _ => missing.push(d),
        }
    }
    (missing, shared)
}

/// The totals after an edit, then only what the edit introduced and what it fixed.
fn report_change(before: &[sb_model::Diagnostic], after: &[sb_model::Diagnostic]) -> String {
    let (new, unchanged) = unmatched(after, before);
    let (resolved, _) = unmatched(before, after);
    let mut text = summary(after);
    if !new.is_empty() {
        text.push_str(&format!("\nnew ({}):", new.len()));
        new.iter().for_each(|d| text.push_str(&line(d)));
    }
    if !resolved.is_empty() {
        text.push_str(&format!("\nresolved ({}):", resolved.len()));
        resolved.iter().for_each(|d| text.push_str(&line(d)));
    }
    if unchanged > 0 {
        text.push_str(&format!(
            "\n{unchanged} diagnostic(s) were already there before this edit; `sb validate` lists them."
        ));
    }
    text
}

fn outline(project: &Project) -> Value {
    let names = |it: Vec<String>| Value::from(it);
    json!({
        "name": project.name,
        "schemaVersion": project.schema_version,
        // One line each: an outline is read whole, so it must stay short.
        "messages": names(project.messages.iter().map(|m| format!(
            "{} {}({})",
            serde_json::to_value(m.kind).ok().and_then(|k| k.as_str().map(str::to_string)).unwrap_or_default(),
            m.name,
            m.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", "),
        )).collect()),
        "sharedFragments": names(project.fragments.iter().map(|f| format!("{} [{}]", f.name, step_ids(&f.steps))).collect()),
        "topics": names(project.topics.iter().map(|t| format!(
            "{}: {} <- {}", t.name, t.message, t.producers.join(", "),
        )).collect()),
        "domains": names(project.domains.iter().map(|d| format!(
            "{}: {}", d.name, d.services.iter().chain(&d.topics).cloned().collect::<Vec<_>>().join(", "),
        )).collect()),
        "services": project.services.iter().enumerate().map(|(i, s)| json!({
            "index": i,
            "name": s.name,
            "rpcs": names(s.rpcs.iter().map(|r| format!("{}({}) -> {} [{}]", r.name, r.request, r.response, step_ids(&r.steps))).collect()),
            "routes": names(s.routes.iter().map(|r| format!("{} {} -> {} [{}]", serde_json::to_value(r.method).ok().and_then(|m| m.as_str().map(str::to_uppercase)).unwrap_or_default(), r.path, r.name, step_ids(&r.steps))).collect()),
            "tables": names(s.tables.iter().map(table_outline).collect()),
            "kind": s.kind,
            "consumers": names(s.consumers.iter().map(|c| match &c.mail {
                Some(m) => format!("{} <- {} mails {}{}{}", c.name, c.topic, m.recipient, m.reply_to.as_ref().map(|r| format!(" (replies to {r})")).unwrap_or_default(), m.sender.as_ref().map(|s| format!(" (from sender {s})")).unwrap_or_default()),
                None => format!("{} <- {}{} [{}]", c.name, c.topic, c.idempotent_on.as_ref().map(|f| format!(" (idempotent on {f})")).unwrap_or_default(), step_ids(&c.steps)),
            }).collect()),
            "mails": names(s.templates.iter().map(|t| format!("{}: {}", t.event_type, t.subject)).collect()),
            "jobs": names(s.jobs.iter().map(|j| format!("{} every {} s [{}]", j.name, j.every_secs, step_ids(&j.steps))).collect()),
            "fragments": names(s.fragments.iter().map(|f| format!("{} [{}]", f.name, step_ids(&f.steps))).collect()),
        })).collect::<Vec<_>>(),
    })
}

/// `shipments(id, order_id) unique(order_id, line_no) index(order_id) fk(order_id, line_no -> order_lines)`: the columns and
/// what constrains them, which an editing client has to know before it writes a query or another constraint.
fn table_outline(t: &sb_model::Table) -> String {
    let list = |columns: &[String]| columns.join(", ");
    let mut out = format!(
        "{}({})",
        t.name,
        t.columns
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let key = t.primary_key();
    if !key.is_empty() {
        out.push_str(&format!(" key({})", key.join(", ")));
    }
    for u in &t.uniques {
        out.push_str(&format!(" unique {}({})", u.name, list(&u.columns)));
    }
    for i in &t.indexes {
        out.push_str(&format!(
            " {}index {}({})",
            if i.unique { "unique " } else { "" },
            i.name,
            list(&i.columns)
        ));
    }
    for f in &t.foreign_keys {
        out.push_str(&format!(
            " fk {}({} -> {}({}))",
            f.name,
            list(&f.columns),
            f.ref_table,
            list(&f.ref_columns)
        ));
    }
    if let Some(tenant) = &t.tenant_column {
        out.push_str(&format!(" tenant({tenant})"));
    }
    if t.soft_delete {
        out.push_str(" soft-delete");
    }
    out
}

/// `h1 let, h2 publish`: the ids to put in a `steps/id=…` selector, with what each step is.
fn step_ids(steps: &[sb_model::Step]) -> String {
    steps
        .iter()
        .map(|s| {
            let kind = serde_json::to_value(s)
                .ok()
                .and_then(|v| v.get("type").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            format!("{} {kind}", s.id())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// ---- JSON Patch (RFC 6902) with selectors, the operations an editing client needs ----
//
// A path is a JSON pointer, except that a segment inside an array may also be `key=value`: it
// designates the one item whose `key` field equals `value` (`/services/name=Orders/rpcs/name=Create`).
// Indexes shift when an item is inserted before them; names and ids do not.

fn unescape(segment: &str) -> String {
    segment.replace("~1", "/").replace("~0", "~")
}

/// What an item's field looks like in a selector.
fn selector_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The position an array segment stands for: an index, or a `key=value` selector.
/// `allow_end` accepts one past the last item (to insert there).
fn locate(items: &[Value], segment: &str, allow_end: bool) -> Result<usize, String> {
    if let Ok(at) = segment.parse::<usize>() {
        return if at < items.len() || (allow_end && at == items.len()) {
            Ok(at)
        } else {
            Err(format!(
                "index {at} is out of range (length {})",
                items.len()
            ))
        };
    }
    let (key, wanted) = segment
        .split_once('=')
        .ok_or_else(|| format!("`{segment}` is neither an array index nor a key=value selector"))?;
    let found: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.get(key).and_then(selector_text).as_deref() == Some(wanted))
        .map(|(at, _)| at)
        .collect();
    match found.as_slice() {
        [at] => Ok(*at),
        [] => {
            let available: Vec<String> = items
                .iter()
                .filter_map(|item| item.get(key).and_then(selector_text))
                .collect();
            Err(format!(
                "no item has {key}={wanted}; available {key}: [{}]",
                available.join(", ")
            ))
        }
        many => Err(format!(
            "{} items have {key}={wanted}; be more specific",
            many.len()
        )),
    }
}

/// Follows one path segment down from `value`.
fn descend<'a>(value: &'a mut Value, segment: &str, at: &str) -> Result<&'a mut Value, String> {
    match value {
        Value::Object(map) => map
            .get_mut(segment)
            .ok_or_else(|| format!("{at}/{segment} does not exist")),
        Value::Array(items) => {
            let position = locate(items, segment, false).map_err(|e| format!("{at}: {e}"))?;
            Ok(&mut items[position])
        }
        _ => Err(format!("{at} is neither an object nor an array")),
    }
}

/// The value a JSON pointer designates (names and ids allowed in arrays), cloned.
fn fetch(document: &mut Value, path: &str) -> Result<Value, String> {
    let pointer = path
        .strip_prefix('/')
        .ok_or("a pointer must start with /")?;
    let mut current = &mut *document;
    let mut walked = String::new();
    for segment in pointer.split('/').map(unescape) {
        current = descend(current, &segment, &walked)?;
        walked.push('/');
        walked.push_str(&segment);
    }
    Ok(current.clone())
}

fn apply_operation(document: &mut Value, operation: &Value) -> Result<(), String> {
    let op = operation
        .get("op")
        .and_then(Value::as_str)
        .ok_or("missing `op`")?;
    if op == "move" || op == "copy" {
        // RFC 6902: copy = add the value found at `from`; move = remove it from there, then add it.
        let from = operation
            .get("from")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("`{op}` needs a `from` pointer"))?;
        let path = operation
            .get("path")
            .and_then(Value::as_str)
            .ok_or("missing `path`")?;
        if op == "move" && (path == from || path.starts_with(&format!("{from}/"))) {
            return Err(format!("cannot move {from} into itself"));
        }
        let moved = fetch(document, from)?;
        if op == "move" {
            apply_operation(document, &json!({ "op": "remove", "path": from }))?;
        }
        return apply_operation(
            document,
            &json!({ "op": "add", "path": path, "value": moved }),
        );
    }
    let path = operation
        .get("path")
        .and_then(Value::as_str)
        .ok_or("missing `path`")?;
    let pointer = path.strip_prefix('/').ok_or(
        "`path` must be a JSON pointer starting with / (use `sb set` to replace everything)",
    )?;
    let mut segments: Vec<String> = pointer.split('/').map(unescape).collect();
    let key = segments.pop().expect("split yields at least one segment");

    let mut parent = &mut *document;
    let mut walked = String::new();
    for segment in &segments {
        parent = descend(parent, segment, &walked)?;
        walked.push('/');
        walked.push_str(segment);
    }
    let parent_path = if walked.is_empty() { "/" } else { &walked };

    let value = || {
        operation
            .get("value")
            .cloned()
            .ok_or(format!("`{op}` needs a `value`"))
    };
    match (op, parent) {
        ("add", Value::Object(map)) => {
            map.insert(key, value()?);
        }
        ("add", Value::Array(items)) => {
            if key == "-" {
                items.push(value()?);
            } else if key.parse::<usize>().is_ok() {
                let at = locate(items, &key, true)?;
                items.insert(at, value()?);
            } else {
                return Err(format!(
                    "`add` needs an index or `-`; to insert next to the item {key}, use insert_before or insert_after"
                ));
            }
        }
        ("insert_before" | "insert_after", Value::Array(items)) => {
            let at = locate(items, &key, false)?;
            items.insert(if op == "insert_before" { at } else { at + 1 }, value()?);
        }
        ("replace", Value::Object(map)) => {
            let slot = map
                .get_mut(&key)
                .ok_or_else(|| format!("{path} does not exist"))?;
            *slot = value()?;
        }
        ("replace", Value::Array(items)) => {
            let at = locate(items, &key, false)?;
            items[at] = value()?;
        }
        ("remove", Value::Object(map)) => {
            map.remove(&key)
                .ok_or_else(|| format!("{path} does not exist"))?;
        }
        ("remove", Value::Array(items)) => {
            let at = locate(items, &key, false)?;
            items.remove(at);
        }
        ("insert_before" | "insert_after", _) => {
            return Err(format!(
                "{op} works inside an array, and {parent_path} is not one"
            ));
        }
        ("add" | "replace" | "remove", _) => {
            return Err(format!("{parent_path} is neither an object nor an array"));
        }
        _ => {
            return Err(format!(
                "unsupported op `{op}` (add, replace, remove, insert_before, insert_after, move, copy)"
            ));
        }
    }
    Ok(())
}

/// The project file's name without `.sb.json`, reduced to lowercase letters, digits and dashes.
pub(crate) fn project_slug(project_file: &Path) -> String {
    let file = project_file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project");
    let stem = file
        .strip_suffix(".sb.json")
        .or_else(|| file.rsplit_once('.').map(|(s, _)| s))
        .unwrap_or(file);
    let slug: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    slug.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Fixture {
        dir: PathBuf,
        file: PathBuf,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("sb-agent-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join("orders.sb.json");
            save_project(&file, &sb_model::sample::orders()).unwrap();
            Fixture { dir, file }
        }

        /// What a command answers on the project of the fixture, and whether it failed.
        fn call(&self, name: &str, args: Value) -> (String, bool) {
            let result = match name {
                "describe" => describe(&self.file),
                "get" => get(&self.file, None),
                "schema" => schema(args["definition"].as_str()),
                "patch" => patch(&self.file, args["operations"].as_array().unwrap()),
                "set" => set(&self.file, args["project"].clone()),
                "validate" => validate(&self.file).map(|(text, _)| text),
                "files" => generated_files(&self.file),
                "cat" => generated_file(&self.file, args["path"].as_str().unwrap()),
                other => panic!("no command {other}"),
            };
            match result {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// The commands of the store, with the folders of the application and the bucket both made for the test.
    #[test]
    fn an_agent_finds_loads_and_stores_projects_by_itself() {
        let dir = std::env::temp_dir().join(format!("sb-agent-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // SAFETY: the only test that touches this variable; the others pass their folders explicitly.
        unsafe { std::env::set_var("XDG_DATA_HOME", dir.join("data")) };
        let (config, _) = crate::s3::testing::fake_server();
        let local = crate::store::Local::system();
        fs::create_dir_all(&local.data).unwrap();
        fs::write(
            local.data.join("test-s3.json"),
            serde_json::to_string(&config).unwrap(),
        )
        .unwrap();

        // Nothing was ever opened: there is no project to work on.
        assert!(current().unwrap_err().contains("sb use"));

        // A project of the editor: its working copy is in the folder of the application.
        let file = local.working_copy("orders-demo");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        save_project(&file, &sb_model::sample::orders()).unwrap();

        let text = versions(&file).unwrap();
        assert!(text.contains("no stored version"), "{text}");
        let text = save_version(&file).unwrap();
        assert!(text.contains("version 1"), "{text}");
        let text = save_version(&file).unwrap();
        assert!(text.contains("nothing new"), "{text}");
        let text = versions(&file).unwrap();
        assert!(text.contains("\"version\": 1"), "{text}");

        // Another agent, which knows of no file: it finds the project by part of its name.
        let text = use_project("nope", None, false).unwrap_err();
        assert!(text.contains("no project"), "{text}");
        let text = use_project("orders", None, false).unwrap();
        assert!(text.contains("version 1"), "{text}");
        // It is the project the commands work on, and the one the app would open next.
        assert_eq!(local.state().last.as_deref(), Some("orders-demo"));
        let loaded = current().unwrap();
        assert!(describe(&loaded).unwrap().contains("Orders"));

        // An edit is kept in the working copy, and is a change the store does not have until it is saved.
        patch(
            &loaded,
            &[json!({ "op": "replace", "path": "/name", "value": "Orders v2" })],
        )
        .unwrap();
        let text = use_project("orders", None, false).unwrap_err();
        assert!(
            text.contains("not stored") && text.contains("sb save"),
            "{text}"
        );
        let text = save_version(&loaded).unwrap();
        assert!(text.contains("version 2"), "{text}");
        let text = use_project("orders", Some(1), false).unwrap();
        assert!(text.contains("version 1"), "{text}");
        let text = get(&loaded, None).unwrap();
        assert!(text.contains("\"name\": \"Orders Demo\""), "{text}");
        fs::remove_dir_all(dir).unwrap();
    }

    /// The tools of the store, with the folders of the application and the bucket both made for the test.
    #[test]
    fn describes_and_validates_the_saved_project() {
        let f = Fixture::new("describe");
        let (outline, err) = f.call("describe", json!({}));
        assert!(!err);
        assert!(outline.contains("\"Orders\"") && outline.contains("GET /orders/{order_id}"));
        // Messages and topics take one line each.
        assert!(
            outline.contains("\"orders.created: OrderCreated <- Orders\""),
            "{outline}"
        );
        assert!(outline.contains("\"event OrderCreated("), "{outline}");
        // Step ids are listed, so that a selector like steps/id=h4 can be written without `sb get`.
        assert!(outline.contains("[h6 sql, h4 respond]"), "{outline}");
        let (report, err) = f.call("validate", json!({}));
        assert!(!err);
        assert!(report.starts_with("0 error(s)"), "{report}");
    }

    #[test]
    fn the_outline_shows_jobs_constraints_and_idempotent_consumers() {
        let f = Fixture::new("outline-showcase");
        save_project(&f.file, &sb_model::sample::showcase()).unwrap();
        let (outline, err) = f.call("describe", json!({}));
        assert!(!err, "{outline}");
        let outline: Value = serde_json::from_str(&outline).unwrap();
        let orders = &outline["services"][0];
        // Jobs, with their period and the ids to select their steps by.
        let jobs: Vec<&str> = orders["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| j.as_str().unwrap())
            .collect();
        assert!(
            jobs.contains(&"cleaner every 420 s [c0 include, c1 log, c2 sql]"),
            "{jobs:?}"
        );
        assert!(
            jobs.contains(&"heartbeat every 3600 s [j1 log]"),
            "{jobs:?}"
        );
        let tables = orders["tables"].as_array().unwrap();
        let shipments = tables
            .iter()
            .find(|t| t.as_str().unwrap().starts_with("shipments("))
            .unwrap()
            .as_str()
            .unwrap();
        assert!(shipments.contains("key(id)"), "{shipments}");
        assert!(
            shipments.contains("unique shipments_line_uq(order_id, line_no)"),
            "{shipments}"
        );
        assert!(
            shipments.contains("index shipments_order_idx(order_id)"),
            "{shipments}"
        );
        assert!(
            shipments.contains(
                "fk shipments_line_fk(order_id, line_no -> order_lines(order_id, line_no))"
            ),
            "{shipments}"
        );
        let order_lines = tables
            .iter()
            .find(|t| t.as_str().unwrap().starts_with("order_lines("))
            .unwrap()
            .as_str()
            .unwrap();
        assert!(
            order_lines.contains("key(order_id, line_no)"),
            "{order_lines}"
        );
        // A consumer says what it deduplicates on.
        let payments = &outline["services"][1]["consumers"][0];
        assert!(
            payments
                .as_str()
                .unwrap()
                .contains("(idempotent on order_id)"),
            "{payments}"
        );
    }

    #[test]
    fn the_example_project_shows_every_feature_and_is_valid() {
        let f = Fixture::new("example");
        let text = pretty(&sb_model::sample::showcase());
        let example: sb_model::Project = serde_json::from_str(&text).unwrap();
        assert!(
            !sb_model::has_errors(&sb_model::validate(&example)),
            "{:?}",
            sb_model::validate(&example)
        );
        // An agent can copy a step of each kind from it...
        for kind in [
            "verifyHmac",
            "requirePermission",
            "rateLimit",
            "encrypt",
            "hashPassword",
            "fail",
            "signJwt",
            "totpVerify",
            "recoveryCodes",
            "passkeyLoginFinish",
            "imageSniff",
            "xlsxRead",
            "objectPut",
            "pdfDocument",
            "pdfText",
            "pdfColumns",
            "pdfTable",
            "pdfFields",
            "pdfImage",
            "pdfSeparator",
            "pdfRender",
            "cacheGet",
            "cacheSet",
            "cacheUpdate",
            "cacheDelete",
            "searchPut",
            "searchDelete",
            "searchQuery",
        ] {
            assert!(text.contains(&format!("\"type\": \"{kind}\"")), "{kind}");
        }
        // ...and the features around them.
        assert!(
            text.contains("\"jobs\"")
                && text.contains("\"idempotentOn\"")
                && text.contains("\"foreignKeys\"")
                && text.contains("\"rules\"")
                && text.contains("\"source\"")
                && text.contains("\"tenantColumn\"")
                && text.contains("\"softDelete\"")
                && text.contains("\"templates\"")
                && text.contains("\"dedupField\"")
        );
        // It does not touch the project file.
        assert_eq!(load_project(&f.file).unwrap(), sb_model::sample::orders());
    }

    #[test]
    fn patch_edits_saves_and_reports_diagnostics() {
        let f = Fixture::new("patch");
        let (text, err) = f.call(
            "patch",
            json!({ "operations": [
                { "op": "replace", "path": "/topics/0/name", "value": "orders.accepted" },
            ]}),
        );
        assert!(!err, "{text}");
        assert!(
            load_project(&f.file)
                .unwrap()
                .topics
                .iter()
                .any(|t| t.name == "orders.accepted")
        );
        // A topic renamed by hand leaves dangling references: the validator says so.
        assert!(text.contains("error(s)"), "{text}");
    }

    #[test]
    fn an_edit_reports_what_it_changed_not_what_was_already_wrong() {
        let f = Fixture::new("diff");
        let edit = |ops: Value| f.call("patch", json!({ "operations": ops })).0;

        // Breaks the project: the new error is listed.
        let broken =
            edit(json!([{ "op": "replace", "path": "/topics/0/message", "value": "Nope" }]));
        assert!(broken.contains("new (1):"), "{broken}");
        assert!(broken.contains("Nope"), "{broken}");
        assert!(!broken.contains("resolved"), "{broken}");

        // An unrelated edit: the error is still there, but it is no news.
        let unrelated = edit(json!([{ "op": "replace", "path": "/name", "value": "Renamed" }]));
        assert!(unrelated.starts_with("saved"), "{unrelated}");
        assert!(unrelated.contains("1 error(s)"), "{unrelated}");
        assert!(!unrelated.contains("new ("), "{unrelated}");
        assert!(
            unrelated.contains("1 diagnostic(s) were already there"),
            "{unrelated}"
        );
        assert!(!unrelated.contains("Nope"), "{unrelated}");

        // The fix: reported as resolved, and the project is clean.
        let fixed = edit(
            json!([{ "op": "replace", "path": "/topics/0/message", "value": "OrderCreated" }]),
        );
        assert!(fixed.contains("0 error(s)"), "{fixed}");
        assert!(fixed.contains("resolved (1):"), "{fixed}");
        assert!(!fixed.contains("were already there"), "{fixed}");
    }

    #[test]
    fn a_diagnostic_is_the_same_when_only_its_path_moved() {
        use sb_model::{Diagnostic, Severity};
        let d = |path: &str| Diagnostic {
            severity: Severity::Error,
            code: "E_X".into(),
            message: "same".into(),
            path: path.into(),
        };
        let text = report_change(&[d("/services/1/a")], &[d("/services/2/a")]);
        assert!(
            !text.contains("new (") && !text.contains("resolved"),
            "{text}"
        );
        assert!(
            text.contains("1 diagnostic(s) were already there"),
            "{text}"
        );
        // Two identical messages are two diagnostics: a second copy is news.
        let text = report_change(&[d("/a")], &[d("/a"), d("/b")]);
        assert!(text.contains("new (1):"), "{text}");
    }

    #[test]
    fn patch_is_all_or_nothing() {
        let f = Fixture::new("atomic");
        let before = fs::read_to_string(&f.file).unwrap();
        let (text, err) = f.call(
            "patch",
            json!({ "operations": [
                { "op": "replace", "path": "/name", "value": "Renamed" },
                { "op": "remove", "path": "/services/99" },
            ]}),
        );
        assert!(err);
        assert!(text.contains("operation 1"), "{text}");
        assert_eq!(fs::read_to_string(&f.file).unwrap(), before);
    }

    #[test]
    fn patch_refuses_a_result_that_is_not_a_project() {
        let f = Fixture::new("shape");
        let before = fs::read_to_string(&f.file).unwrap();
        let (text, err) = f.call(
            "patch",
            json!({ "operations": [{ "op": "replace", "path": "/services", "value": "oops" }] }),
        );
        assert!(err);
        assert!(text.contains("not a valid project"), "{text}");
        assert_eq!(fs::read_to_string(&f.file).unwrap(), before);
    }

    #[test]
    fn patch_adds_to_arrays_and_escapes_pointers() {
        let mut doc = json!({ "a": [1, 3], "b/c": { "d~e": 1 } });
        apply_operation(
            &mut doc,
            &json!({ "op": "add", "path": "/a/1", "value": 2 }),
        )
        .unwrap();
        apply_operation(
            &mut doc,
            &json!({ "op": "add", "path": "/a/-", "value": 4 }),
        )
        .unwrap();
        apply_operation(
            &mut doc,
            &json!({ "op": "replace", "path": "/b~1c/d~0e", "value": 9 }),
        )
        .unwrap();
        assert_eq!(doc, json!({ "a": [1, 2, 3, 4], "b/c": { "d~e": 9 } }));
        assert!(
            apply_operation(
                &mut doc,
                &json!({ "op": "replace", "path": "/zz", "value": 1 })
            )
            .is_err()
        );
        assert!(
            apply_operation(
                &mut doc,
                &json!({ "op": "add", "path": "/a/9", "value": 1 })
            )
            .is_err()
        );
        assert!(
            apply_operation(&mut doc, &json!({ "op": "move", "path": "/a", "value": 1 })).is_err()
        );
    }

    #[test]
    fn get_schema_lists_definitions_and_returns_one_with_what_it_references() {
        let f = Fixture::new("schema");
        let (list, err) = f.call("schema", json!({}));
        assert!(!err);
        assert!(list.contains("\nStep: One block of a handler"), "{list}");
        // Every line is one whole sentence, not a doc comment cut at the line wrap.
        assert!(list.lines().skip(1).all(|l| !l.ends_with(':')), "{list}");

        let (step, err) = f.call("schema", json!({ "definition": "Step" }));
        assert!(!err);
        let schema: Value = serde_json::from_str(&step).unwrap();
        let defs = schema["$defs"].as_object().unwrap();
        for name in [
            "Step",
            "Expr",
            "Condition",
            "CmpOp",
            "SqlOp",
            "SqlCondition",
        ] {
            assert!(
                defs.contains_key(name),
                "{name} missing from {:?}",
                defs.keys().collect::<Vec<_>>()
            );
        }
        assert!(!defs.contains_key("Project"));
        assert!(step.contains("\"sql\"") && step.contains("\"branch\""));

        let (text, err) = f.call("schema", json!({ "definition": "Nope" }));
        assert!(err);
        assert!(text.contains("known:") && text.contains("Step"), "{text}");
    }

    #[test]
    fn selectors_address_items_by_name_or_id_instead_of_by_index() {
        let f = Fixture::new("selectors");
        let (text, err) = f.call("patch", json!({ "operations": [
            { "op": "replace", "path": "/services/name=Orders/port", "value": 6001 },
            { "op": "replace", "path": "/services/name=Orders/routes/name=get_order/steps/id=h4/fields/field=status/value",
              "value": { "kind": "literal", "value": "X" } },
        ]}));
        assert!(!err, "{text}");
        let project = load_project(&f.file).unwrap();
        let orders = project
            .services
            .iter()
            .find(|s| s.name == "Orders")
            .unwrap();
        assert_eq!(orders.port, 6001);
        // Selectors keep working after an insertion has shifted every later index.
        let (text, err) = f.call("patch", json!({ "operations": [
            { "op": "insert_before", "path": "/services/name=Orders/routes/name=get_order/steps/id=h4",
              "value": { "type": "log", "id": "n1", "level": "info", "message": "reading" } },
            { "op": "remove", "path": "/services/name=Orders/routes/name=get_order/steps/id=h4/fields/field=order_id" },
        ]}));
        assert!(!err, "{text}");
        let project = load_project(&f.file).unwrap();
        let orders = project
            .services
            .iter()
            .find(|s| s.name == "Orders")
            .unwrap();
        let route = orders
            .routes
            .iter()
            .find(|r| r.name == "get_order")
            .unwrap();
        assert_eq!(route.steps.len(), 3);
        assert_eq!(route.steps[1].id(), "n1");
        assert_eq!(route.steps[2].id(), "h4");
    }

    #[test]
    fn move_and_copy_relocate_items_between_pointers() {
        let mut doc = json!({
            "services": [
                { "name": "A", "routes": [{ "name": "r1" }, { "name": "r2" }] },
                { "name": "B", "routes": [] }
            ]
        });
        apply_operation(
            &mut doc,
            &json!({ "op": "move", "from": "/services/name=A/routes/name=r1", "path": "/services/name=B/routes/-" }),
        )
        .unwrap();
        apply_operation(
            &mut doc,
            &json!({ "op": "copy", "from": "/services/name=A/routes/name=r2", "path": "/services/name=B/routes/-" }),
        )
        .unwrap();
        assert_eq!(doc["services"][0]["routes"], json!([{ "name": "r2" }]));
        assert_eq!(
            doc["services"][1]["routes"],
            json!([{ "name": "r1" }, { "name": "r2" }])
        );
        let before = doc.clone();
        let err = apply_operation(
            &mut doc,
            &json!({ "op": "move", "from": "/services/0", "path": "/services/0/routes/-" }),
        )
        .unwrap_err();
        assert!(err.contains("into itself"), "{err}");
        assert!(apply_operation(&mut doc, &json!({ "op": "copy", "path": "/x" })).is_err());
        assert_eq!(doc, before);
    }

    #[test]
    fn insert_before_and_after_place_the_value_next_to_the_anchor() {
        let mut doc = json!({ "steps": [{ "id": "a" }, { "id": "b" }] });
        apply_operation(
            &mut doc,
            &json!({ "op": "insert_after", "path": "/steps/id=a", "value": { "id": "x" } }),
        )
        .unwrap();
        apply_operation(
            &mut doc,
            &json!({ "op": "insert_before", "path": "/steps/id=a", "value": { "id": "w" } }),
        )
        .unwrap();
        apply_operation(
            &mut doc,
            &json!({ "op": "insert_after", "path": "/steps/id=b", "value": { "id": "z" } }),
        )
        .unwrap();
        let ids: Vec<_> = doc["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["w", "a", "x", "b", "z"]);
        // `add` with a selector is ambiguous (before? after?): the error says which ops to use.
        let err = apply_operation(
            &mut doc,
            &json!({ "op": "add", "path": "/steps/id=a", "value": {} }),
        )
        .unwrap_err();
        assert!(err.contains("insert_before"), "{err}");
        assert!(
            apply_operation(
                &mut doc,
                &json!({ "op": "insert_after", "path": "/steps/id=nope", "value": {} })
            )
            .is_err()
        );
        assert!(
            apply_operation(
                &mut doc,
                &json!({ "op": "insert_after", "path": "/steps/id=a" })
            )
            .is_err()
        );
    }

    #[test]
    fn a_selector_that_matches_nothing_or_many_says_what_exists() {
        let mut doc = json!({ "services": [{ "name": "A", "n": 1 }, { "name": "B", "n": 1 }] });
        let missing = apply_operation(
            &mut doc,
            &json!({ "op": "replace", "path": "/services/name=C/n", "value": 2 }),
        )
        .unwrap_err();
        assert!(
            missing.contains("no item has name=C") && missing.contains("A, B"),
            "{missing}"
        );
        let many = apply_operation(
            &mut doc,
            &json!({ "op": "replace", "path": "/services/n=1/name", "value": "Z" }),
        )
        .unwrap_err();
        assert!(many.contains("2 items have n=1"), "{many}");
        // The failed operations touched nothing.
        assert_eq!(doc["services"][0]["name"], "A");
    }

    #[test]
    fn selectors_read_numbers_and_escaped_values() {
        let mut doc = json!({ "routes": [{ "path": "/orders/{id}", "status": 200 }, { "path": "/x", "status": 201 }] });
        apply_operation(
            &mut doc,
            &json!({ "op": "replace", "path": "/routes/path=~1orders~1{id}/status", "value": 202 }),
        )
        .unwrap();
        apply_operation(
            &mut doc,
            &json!({ "op": "remove", "path": "/routes/status=201" }),
        )
        .unwrap();
        assert_eq!(
            doc,
            json!({ "routes": [{ "path": "/orders/{id}", "status": 202 }] })
        );
    }

    #[test]
    fn unknown_fields_are_reported_not_lost_silently() {
        let f = Fixture::new("unknown");
        let mut doc = serde_json::to_value(Project::new("P")).unwrap();
        doc["bogusOption"] = json!("x");
        doc["flag"] = json!(false);
        let (text, err) = f.call("set", json!({ "project": doc }));
        assert!(!err, "{text}");
        assert!(
            text.contains("WARNING") && text.contains("/bogusOption"),
            "{text}"
        );
        assert!(!text.contains("/flag"), "{text}");
        let (text, _) = f.call(
            "set",
            json!({ "project": serde_json::to_value(Project::new("P")).unwrap() }),
        );
        assert!(!text.contains("WARNING"), "{text}");
    }

    #[test]
    fn set_project_replaces_the_file() {
        let f = Fixture::new("set");
        let empty = serde_json::to_value(Project::new("Vide")).unwrap();
        let (text, err) = f.call("set", json!({ "project": empty }));
        assert!(!err, "{text}");
        assert_eq!(load_project(&f.file).unwrap().name, "Vide");
    }

    #[test]
    fn generated_files_can_be_listed_read_and_exported() {
        let f = Fixture::new("gen");
        let (list, err) = f.call("files", json!({}));
        assert!(!err);
        assert!(list.lines().any(|l| l == "contracts/src/lib.rs"), "{list}");
        let (content, err) = f.call("cat", json!({ "path": "contracts/src/lib.rs" }));
        assert!(!err && content.contains("pub"), "{content}");
        assert!(f.call("cat", json!({ "path": "nope.rs" })).1);
    }

    #[test]
    fn generation_tools_refuse_a_project_with_errors() {
        let f = Fixture::new("blocked");
        f.call("patch", json!({ "operations": [{ "op": "replace", "path": "/topics/0/message", "value": "Nope" }] }));
        let (text, err) = f.call("files", json!({}));
        assert!(err);
        assert!(text.contains("has errors"), "{text}");
    }
}
