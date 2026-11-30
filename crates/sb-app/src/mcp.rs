//! A Model Context Protocol server over stdio, so that an AI client (Claude Code, Claude Desktop…)
//! can read, edit, validate and export a Service Builder project.
//!
//! The server holds no project in memory: every call reads the project file and every edit writes it back, so
//! it always sees what the desktop app saved and the app sees what the client changed. The file is the one the
//! server was started on, or the last one the app opened, and `load_project` changes it: an agent finds a project of
//! the S3 store with `search_projects` and loads it by itself. Stdout carries nothing but protocol messages (one
//! JSON object per line); diagnostics go to stderr.

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use sb_model::{Project, Severity, has_errors};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{analyze, export_project, load_project, save_project};

const PROTOCOL: &str = "2025-06-18";
const SUPPORTED_PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const PARSE_ERROR: i64 = -32700;

/// A tool as the desktop app lists it.
#[derive(Debug, Clone, Serialize)]
pub struct ToolSummary {
    pub name: &'static str,
    pub description: &'static str,
}

struct ToolDef {
    name: &'static str,
    description: &'static str,
    /// Properties of the input object and the ones that are required.
    properties: fn() -> Value,
    required: &'static [&'static str],
}

fn no_properties() -> Value {
    json!({})
}

const TOOLS: &[ToolDef] = &[
    ToolDef {
        name: "search_projects",
        description: "Searches the projects Service Builder keeps: the ones in its S3 store (Garage) and the ones opened on this machine, by part of their id or name (no query: all of them). Each result gives the id to pass to load_project, the latest stored version and where the project is. Use it when no project is loaded, or to work on another one.",
        properties: || json!({ "query": { "type": "string", "description": "Part of the id or of the name, any case. Omit to list every project." } }),
        required: &[],
    },
    ToolDef {
        name: "load_project",
        description: "Makes a project the one every other tool works on, and the one the Service Builder window shows (when it has no unsaved changes). The project comes from the S3 store into its working copy on this machine; one that was never stored is opened from this machine. Give its id, or its name (an exact one, or text that only one project holds). `version` loads an older version, which then counts as a change to store. Refuses to overwrite changes that were not stored with save_version, unless `discard_local` is true.",
        properties: || {
            json!({
                "project": { "type": "string", "description": "Id or name, as search_projects lists them." },
                "version": { "type": "integer", "description": "An older version, as list_versions lists them. Omit for the latest." },
                "discard_local": { "type": "boolean", "description": "Overwrite working-copy changes that were not stored." }
            })
        },
        required: &["project"],
    },
    ToolDef {
        name: "list_versions",
        description: "The stored versions of the current project in the S3 store, the newest first, with their date and size. Each save_version that changed something made one.",
        properties: no_properties,
        required: &[],
    },
    ToolDef {
        name: "save_version",
        description: "Stores the current project in the S3 store as a new version (nothing happens if it did not change since the last one). The edits of patch_project and set_project only reach the working copy: call this when a set of edits is done and valid.",
        properties: no_properties,
        required: &[],
    },
    ToolDef {
        name: "describe_project",
        description: "Outline of the project: messages, topics, and for each service its RPCs, routes, tables (with their unique constraints, indexes and foreign keys), consumers and scheduled jobs, with the id and type of each step. Start here, then read details with get_project.",
        properties: no_properties,
        required: &[],
    },
    ToolDef {
        name: "get_project",
        description: "The whole project as JSON, exactly as stored in the project file.",
        properties: no_properties,
        required: &[],
    },
    ToolDef {
        name: "get_schema",
        description: "JSON Schema of the project file, derived from the model itself: every step type, field, enum value and operator. Without `definition` it lists the definitions; with one (for example Step, Expr, Condition, SqlCondition) it returns that definition with the ones it references.",
        properties: || json!({ "definition": { "type": "string", "description": "Name of a definition, as listed by get_schema without argument." } }),
        required: &[],
    },
    ToolDef {
        name: "get_example_project",
        description: "A complete, valid example project (Orders, Payments, Notifications) to copy the JSON structure from. It shows every kind of step and the features around them: HTTP routes with a rate limit, a status and cookies, a signed webhook (verifyHmac), a single-use token consumed by UPDATE ... RETURNING, password hashing, encryption, field rules, access tokens (signJwt, verifyJwt, jwks), request fields read from a header or a cookie, a TOTP second factor with recovery codes, passkeys (WebAuthn), image checks and object storage (S3), an idempotent consumer, a scheduled job, composite foreign keys, a table scoped to its tenant with a soft delete, a ready-made mail service (kind `mta`: its events are consumers with a `mail` rule, its mails are `templates`) and a ready-made real-time service (kind `realtime`: SSE streams fed by a DragonflyDB channel, with its five `realtime` settings). Does not touch the project file.",
        properties: no_properties,
        required: &[],
    },
    ToolDef {
        name: "patch_project",
        description: "Edits the project with RFC 6902 operations (add, replace, remove; JSON pointers like /services/0/routes/-) plus insert_before, insert_after, move and copy (between two pointers, e.g. to move a route to another service), and with items addressed by name or id (/services/name=Orders/consumers/name=on_paid/steps/id=h2) rather than by index, validates the result once and saves it. Operations (or one operation's `value`) can be read from a JSON file the server can see (`operations_path`, `value_path`), so a script can prepare a large change. Put every edit of a step in one call: nothing is written if an operation fails or the result is not a project. Returns the totals and only the diagnostics this edit introduced or fixed (`validate` lists them all).",
        properties: || {
            json!({ "operations": {
                "type": "array",
                "description": "Applied in order.",
                "items": {
                    "type": "object",
                    "properties": {
                        "op": { "type": "string", "enum": ["add", "replace", "remove", "insert_before", "insert_after", "move", "copy"], "description": "insert_before and insert_after put `value` next to the array item `path` designates. move and copy take the value at `from` (a service, route, table, consumer, step...) and add it at `path`, so a big item changes service without being re-sent." },
                        "from": { "type": "string", "description": "Source pointer of move and copy; same syntax as path." },
                        "path": { "type": "string", "description": "JSON pointer. In an array a segment may be an index or key=value, which selects the item whose key equals value: /services/name=Orders/rpcs/name=CreateOrder/steps/id=h2. Prefer names and ids: indexes shift when something is inserted." },
                        "value": { "description": "New value for add and replace." },
                        "value_path": { "type": "string", "description": "Instead of `value`: path of a JSON file holding the value." }
                    },
                    "required": ["op", "path"]
                }
            },
            "operations_path": { "type": "string", "description": "Instead of `operations`: path of a JSON file holding the array of operations." }})
        },
        required: &[],
    },
    ToolDef {
        name: "set_project",
        description: "Replaces the whole project with the given JSON, validates it and saves it. Prefer patch_project for small edits. Reports like patch_project. The project can be read from a JSON file with `path`.",
        properties: || {
            json!({
                "project": { "type": "object", "description": "A complete project." },
                "path": { "type": "string", "description": "Instead of `project`: path of a JSON file holding the project." }
            })
        },
        required: &[],
    },
    ToolDef {
        name: "validate",
        description: "Validates the saved project. Errors block code generation; warnings do not.",
        properties: no_properties,
        required: &[],
    },
    ToolDef {
        name: "list_generated_files",
        description: "Paths of the files the project generates. Fails while the project has errors.",
        properties: no_properties,
        required: &[],
    },
    ToolDef {
        name: "read_generated_file",
        description: "Content of one generated file, by the path list_generated_files returns.",
        properties: || json!({ "path": { "type": "string" } }),
        required: &["path"],
    },
    ToolDef {
        name: "submit_report",
        description: "Tells the Service Builder maintainers what is missing or could be better (a logic block, a field, a check, a tool). Call it when Service Builder asks for a report, or whenever you hit a real limitation. The user reads the report and decides whether it is published as a GitHub issue, so describe the general need only: no project names, secrets or file contents.",
        properties: || {
            json!({
                "summary": { "type": "string", "description": "One or two sentences of context, optional." },
                "suggestions": {
                    "type": "array",
                    "description": "1 to 5 concrete suggestions.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "description": "What to add, in a few words." },
                            "details": { "type": "string", "description": "Why it helps, and how it could work." }
                        },
                        "required": ["title"]
                    }
                }
            })
        },
        required: &["suggestions"],
    },
    ToolDef {
        name: "export_code",
        description: "Writes the generated Cargo workspace into a directory (empty, or a previous export: its files are overwritten). Fails while the project has errors.",
        properties: || json!({ "dir": { "type": "string", "description": "Absolute path of the destination folder." } }),
        required: &["dir"],
    },
];

pub fn tool_summaries() -> Vec<ToolSummary> {
    TOOLS
        .iter()
        .map(|t| ToolSummary {
            name: t.name,
            description: t.description,
        })
        .collect()
}

fn tools_list() -> Value {
    let tools: Vec<Value> = TOOLS
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": { "type": "object", "properties": (t.properties)(), "required": t.required },
            })
        })
        .collect();
    json!({ "tools": tools })
}

/// What a connection works on: the project file, which `load_project` changes.
pub struct Session {
    project: Option<PathBuf>,
}

impl Session {
    pub fn at(project: Option<&Path>) -> Self {
        Self {
            project: project.map(Path::to_path_buf),
        }
    }

    fn require(&self) -> Result<&Path, String> {
        self.project.as_deref().ok_or_else(|| {
            "no project is loaded: search_projects, then load_project (or start the server on a project file)"
                .to_string()
        })
    }
}

/// Serves the protocol on `input`/`output` until `input` closes. Without a project, the one the app opened last.
pub fn serve<'a>(
    project: impl Into<Option<&'a Path>>,
    input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let mut session = Session::at(project.into());
    if session.project.is_none() {
        session.project = crate::store::Store::system()
            .local
            .state()
            .last_open()
            .map(|r| PathBuf::from(&r.path));
    }
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => handle_in(&mut session, &message),
            Err(e) => Some(error_reply(
                &Value::Null,
                PARSE_ERROR,
                &format!("parse error: {e}"),
            )),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn result_reply(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_reply(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// One message in, at most one reply out, on a connection that works on `project`.
pub fn handle(project: &Path, message: &Value) -> Option<Value> {
    handle_in(&mut Session::at(Some(project)), message)
}

/// One message in, at most one reply out. Notifications (no `id`) never get a reply.
pub fn handle_in(session: &mut Session, message: &Value) -> Option<Value> {
    let id = message.get("id")?;
    let params = message.get("params").unwrap_or(&Value::Null);
    let reply = match message.get("method").and_then(Value::as_str) {
        Some("initialize") => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let protocol = asked
                .filter(|p| SUPPORTED_PROTOCOLS.contains(p))
                .unwrap_or(PROTOCOL);
            result_reply(
                id,
                json!({
                    "protocolVersion": protocol,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "service-builder", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "Edits a Service Builder project (event-driven Rust backends). Without a loaded project: search_projects, then load_project. Call describe_project first; edit with patch_project; check with validate; keep the result with save_version.",
                }),
            )
        }
        Some("ping") => result_reply(id, json!({})),
        Some("tools/list") => result_reply(id, tools_list()),
        Some("tools/call") => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error_reply(id, INVALID_PARAMS, "missing tool name"));
            };
            if !TOOLS.iter().any(|t| t.name == name) {
                return Some(error_reply(
                    id,
                    INVALID_PARAMS,
                    &format!("unknown tool {name}"),
                ));
            }
            let arguments = params.get("arguments").unwrap_or(&Value::Null);
            // A failing tool is a result the model can read and react to, not a protocol error.
            let (text, is_error) = match call_tool(session, name, arguments) {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            let mut content = vec![json!({ "type": "text", "text": text })];
            // Every few calls the agent is asked, in the result itself, for a feedback report.
            if name != "submit_report"
                && let Some(project) = session.project.as_deref()
                && crate::feedback::tick(project)
            {
                content.push(json!({ "type": "text", "text": crate::feedback::request_text() }));
            }
            result_reply(id, json!({ "content": content, "isError": is_error }))
        }
        Some(other) => error_reply(id, METHOD_NOT_FOUND, &format!("method not found: {other}")),
        None => error_reply(id, METHOD_NOT_FOUND, "missing method"),
    };
    Some(reply)
}

fn read_json_file(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{path} is not valid JSON: {e}"))
}

fn call_tool(session: &mut Session, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "search_projects" => search_projects(args),
        "load_project" => load_project_tool(session, args),
        "list_versions" => list_versions(session.require()?),
        "save_version" => save_version(session.require()?),
        // These two do not read the project.
        "get_schema" => schema_tool(args.get("definition").and_then(Value::as_str)),
        "get_example_project" => Ok(pretty(&sb_model::sample::showcase())),
        _ => call_project_tool(session.require()?, name, args),
    }
}

fn call_project_tool(project: &Path, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "describe_project" => Ok(pretty(&outline(&load_project(project)?))),
        "get_project" => Ok(pretty(&load_project(project)?)),
        "get_schema" => schema_tool(args.get("definition").and_then(Value::as_str)),
        "get_example_project" => Ok(pretty(&sb_model::sample::showcase())),
        "patch_project" => {
            let from_file = match args.get("operations_path").and_then(Value::as_str) {
                Some(path) => Some(read_json_file(path)?),
                None => None,
            };
            let operations = from_file
                .as_ref()
                .or_else(|| args.get("operations"))
                .and_then(Value::as_array)
                .ok_or("`operations` (or `operations_path`) must give an array")?;
            // Nothing is saved before every operation went through, so a failure leaves the file as it was.
            let mut document =
                serde_json::to_value(load_project(project)?).map_err(|e| e.to_string())?;
            for (i, operation) in operations.iter().enumerate() {
                let mut operation = operation.clone();
                if let Some(path) = operation.get("value_path").and_then(Value::as_str) {
                    let value = read_json_file(path).map_err(|e| format!("operation {i}: {e}"))?;
                    operation["value"] = value;
                }
                apply_operation(&mut document, &operation)
                    .map_err(|e| format!("operation {i}: {e}"))?;
            }
            store(project, document)
        }
        "set_project" => store(
            project,
            match args.get("path").and_then(Value::as_str) {
                Some(path) => read_json_file(path)?,
                None => args
                    .get("project")
                    .cloned()
                    .ok_or("`project` (or `path`) is required")?,
            },
        ),
        "validate" => Ok(report(&sb_codegen::diagnose(&load_project(project)?))),
        "list_generated_files" => {
            let files = generated(project)?;
            Ok(files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "read_generated_file" => {
            let wanted = string_arg(args, "path")?;
            generated(project)?
                .into_iter()
                .find(|f| f.path == wanted)
                .map(|f| f.content)
                .ok_or_else(|| format!("no generated file {wanted}; see list_generated_files"))
        }
        "submit_report" => crate::feedback::submit(project, args),
        "export_code" => {
            let report =
                export_project(&load_project(project)?, Path::new(string_arg(args, "dir")?))?;
            Ok(format!("wrote {} files to {}", report.files, report.dir))
        }
        _ => Err(format!("unknown tool {name}")),
    }
}

// ---- The projects of the store ----

/// The text of the date a project was saved, without the fraction of second: `2026-11-18T12:46:03Z`.
fn short_date(date: &str) -> String {
    match date.split_once('.') {
        Some((seconds, _)) => format!("{seconds}Z"),
        None => date.to_string(),
    }
}

fn search_projects(args: &Value) -> Result<String, String> {
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let found = crate::store::Store::system().search(query);
    let projects: Vec<Value> = found
        .projects
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "latestVersion": p.version,
                "updatedAt": short_date(&p.updated_at),
                "where": p.source.to_string(),
            })
        })
        .collect();
    let mut text = if projects.is_empty() {
        match query {
            "" => "no project yet".to_string(),
            q => format!("no project matches \"{q}\""),
        }
    } else {
        pretty(&projects)
    };
    if let Some(e) = found.bucket_error {
        text.push_str(&format!(
            "\nthe S3 store could not be read ({e}): only the projects opened on this machine are listed"
        ));
    }
    Ok(text)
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
        [] => Err(format!("no project \"{text}\"; see search_projects")),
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

fn load_project_tool(session: &mut Session, args: &Value) -> Result<String, String> {
    let wanted = string_arg(args, "project")?;
    let version = match args.get("version") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("`version` must be a version number")?,
        ),
    };
    let discard = args
        .get("discard_local")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let store = crate::store::Store::system();
    let id = resolve(&store, wanted)?;
    let pulled = store.pull(&id, version, discard)?;
    // Whoever reads the file next gets it checked, and the answer tells what the agent now works on.
    let project = load_project(&pulled.path)?;
    session.project = Some(pulled.path.clone());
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

fn list_versions(project: &Path) -> Result<String, String> {
    let store = crate::store::Store::system();
    let name = load_project(project)?.name;
    let id = store.id_of(project, &name);
    let versions = store.remote()?.versions(&id)?;
    if versions.is_empty() {
        return Ok(format!(
            "{id} has no stored version yet: save_version makes the first"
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

fn save_version(project: &Path) -> Result<String, String> {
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

fn schema_tool(definition: Option<&str>) -> Result<String, String> {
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
            "Root: Project. Pass one of these as `definition` to get it:\n{}",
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

fn string_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` must be a string"))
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
             (typo, or a build older than the feature; see get_schema): {}",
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
            "\n{unchanged} diagnostic(s) were already there before this edit; `validate` lists them."
        ));
    }
    text
}

fn outline(project: &Project) -> Value {
    let names = |it: Vec<String>| Value::from(it);
    json!({
        "name": project.name,
        "schemaVersion": project.schema_version,
        "messages": project.messages.iter().map(|m| json!({
            "name": m.name,
            "kind": m.kind,
            "fields": m.fields.iter().map(|f| f.name.clone()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "topics": project.topics.iter().map(|t| json!({
            "name": t.name, "message": t.message, "producers": t.producers,
        })).collect::<Vec<_>>(),
        "services": project.services.iter().enumerate().map(|(i, s)| json!({
            "index": i,
            "name": s.name,
            "rpcs": names(s.rpcs.iter().map(|r| format!("{}({}) -> {} [{}]", r.name, r.request, r.response, step_ids(&r.steps))).collect()),
            "routes": names(s.routes.iter().map(|r| format!("{} {} -> {} [{}]", serde_json::to_value(r.method).ok().and_then(|m| m.as_str().map(str::to_uppercase)).unwrap_or_default(), r.path, r.name, step_ids(&r.steps))).collect()),
            "tables": names(s.tables.iter().map(table_outline).collect()),
            "kind": s.kind,
            "consumers": names(s.consumers.iter().map(|c| match &c.mail {
                Some(m) => format!("{} <- {} mails {}{}", c.name, c.topic, m.recipient, format!("{}{}", m.reply_to.as_ref().map(|r| format!(" (replies to {r})")).unwrap_or_default(), m.sender.as_ref().map(|s| format!(" (from sender {s})")).unwrap_or_default())),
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
        .ok_or("`from` must be a JSON pointer starting with /")?;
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
        "`path` must be a JSON pointer starting with / (use set_project to replace everything)",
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

// ---- Activation: the entry of the client configuration that starts this server ----

/// Where the project's MCP entry stands in the `.mcp.json` next to the project file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryState {
    /// No entry for this project.
    Off,
    /// The entry starts this very program on this very project.
    On,
    /// An entry exists but starts something else (the app moved or was updated).
    Stale,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activation {
    /// The `.mcp.json` that is read and written.
    pub config_path: String,
    /// Key of the entry in `mcpServers`.
    pub server_name: String,
    pub state: EntryState,
}

/// `.mcp.json` is the project-scoped configuration Claude Code reads from the folder it runs in.
pub fn config_path(project_file: &Path) -> PathBuf {
    project_file
        .parent()
        .unwrap_or(Path::new("."))
        .join(".mcp.json")
}

/// One entry per project file, so two projects in the same folder do not overwrite each other.
pub fn server_name(project_file: &Path) -> String {
    format!("service-builder-{}", project_slug(project_file))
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

/// What the client runs: this program in `mcp` mode on the project file.
pub fn server_entry(command: &str, project_file: &Path) -> Value {
    json!({
        "type": "stdio",
        "command": command,
        "args": ["mcp", project_file.display().to_string()],
        "env": {},
    })
}

fn read_config(path: &Path) -> Result<Value, String> {
    match fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(json!({})),
        Ok(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| {
                format!(
                    "{} is not a JSON object; fix or remove it first",
                    path.display()
                )
            }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn write_config(path: &Path, config: &Value) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, pretty(config) + "\n")
        .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

pub fn activation(project_file: &Path, command: &str) -> Result<Activation, String> {
    let path = config_path(project_file);
    let name = server_name(project_file);
    let state = match read_config(&path)?.pointer(&format!("/mcpServers/{name}")) {
        None => EntryState::Off,
        Some(entry) if *entry == server_entry(command, project_file) => EntryState::On,
        Some(_) => EntryState::Stale,
    };
    Ok(Activation {
        config_path: path.display().to_string(),
        server_name: name,
        state,
    })
}

/// Adds (or refreshes) the project's entry, leaving every other entry of the file alone.
pub fn enable(project_file: &Path, command: &str) -> Result<Activation, String> {
    let path = config_path(project_file);
    let mut config = read_config(&path)?;
    let servers = config
        .as_object_mut()
        .expect("read_config returns an object")
        .entry("mcpServers")
        .or_insert_with(|| json!({}));
    servers
        .as_object_mut()
        .ok_or_else(|| format!("`mcpServers` in {} is not an object", path.display()))?
        .insert(
            server_name(project_file),
            server_entry(command, project_file),
        );
    write_config(&path, &config)?;
    activation(project_file, command)
}

pub fn disable(project_file: &Path, command: &str) -> Result<Activation, String> {
    let path = config_path(project_file);
    let mut config = read_config(&path)?;
    if let Some(servers) = config.get_mut("mcpServers").and_then(Value::as_object_mut)
        && servers.remove(&server_name(project_file)).is_some()
    {
        write_config(&path, &config)?;
    }
    activation(project_file, command)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        dir: PathBuf,
        file: PathBuf,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("sb-mcp-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join("orders.sb.json");
            save_project(&file, &sb_model::sample::orders()).unwrap();
            Fixture { dir, file }
        }

        fn call(&self, name: &str, args: Value) -> (String, bool) {
            let reply = handle(
                &self.file,
                &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }),
            )
            .unwrap();
            let result = &reply["result"];
            (
                result["content"][0]["text"].as_str().unwrap().to_string(),
                result["isError"].as_bool().unwrap(),
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn initialize_negotiates_the_protocol_and_advertises_tools() {
        let f = Fixture::new("init");
        let reply = handle(&f.file, &json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert!(reply["result"]["capabilities"]["tools"].is_object());
        let unknown = handle(&f.file, &json!({ "id": 0, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } })).unwrap();
        assert_eq!(unknown["result"]["protocolVersion"], PROTOCOL);
    }

    #[test]
    fn notifications_get_no_reply_and_unknown_methods_an_error() {
        let f = Fixture::new("notif");
        assert!(
            handle(
                &f.file,
                &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
            )
            .is_none()
        );
        let reply = handle(&f.file, &json!({ "id": 3, "method": "resources/list" })).unwrap();
        assert_eq!(reply["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(reply["id"], 3);
    }

    #[test]
    fn lists_every_tool_with_an_input_schema() {
        let f = Fixture::new("list");
        let reply = handle(&f.file, &json!({ "id": 1, "method": "tools/list" })).unwrap();
        let tools = reply["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), TOOLS.len());
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"
            && !t["description"].as_str().unwrap().is_empty()));
    }

    /// The tools of the store, with the folders of the application and the bucket both made for the test.
    #[test]
    fn an_agent_finds_loads_and_stores_projects_by_itself() {
        let dir = std::env::temp_dir().join(format!("sb-mcp-store-{}", std::process::id()));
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

        let call = |session: &mut Session, name: &str, args: Value| {
            let reply = handle_in(
                session,
                &json!({ "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }),
            )
            .unwrap();
            let result = &reply["result"];
            (
                result["content"][0]["text"].as_str().unwrap().to_string(),
                result["isError"] == true,
            )
        };

        // A project of the editor: its working copy is in the folder of the application.
        let file = local.working_copy("orders-demo");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        save_project(&file, &sb_model::sample::orders()).unwrap();
        let mut agent = Session::at(Some(&file));

        let (text, err) = call(&mut agent, "list_versions", json!({}));
        assert!(!err && text.contains("no stored version"), "{text}");
        let (text, err) = call(&mut agent, "save_version", json!({}));
        assert!(!err && text.contains("version 1"), "{text}");
        let (text, _) = call(&mut agent, "save_version", json!({}));
        assert!(text.contains("nothing new"), "{text}");
        let (text, _) = call(&mut agent, "list_versions", json!({}));
        assert!(text.contains("\"version\": 1"), "{text}");

        // Another agent, started on no project at all: it can do nothing but look for one.
        let mut other = Session::at(None);
        let (text, err) = call(&mut other, "describe_project", json!({}));
        assert!(err && text.contains("search_projects"), "{text}");
        let (text, _) = call(&mut other, "get_example_project", json!({}));
        assert!(text.contains("services"));
        let (text, err) = call(&mut other, "search_projects", json!({ "query": "ORDER" }));
        assert!(
            !err && text.contains("\"id\": \"orders-demo\"") && text.contains("bucket+local"),
            "{text}"
        );
        let (text, _) = call(
            &mut other,
            "search_projects",
            json!({ "query": "nothing like it" }),
        );
        assert!(text.contains("no project matches"), "{text}");

        let (text, err) = call(&mut other, "load_project", json!({ "project": "nope" }));
        assert!(err && text.contains("no project"), "{text}");
        let (text, err) = call(&mut other, "load_project", json!({ "project": "orders" }));
        assert!(!err && text.contains("version 1"), "{text}");
        let (text, err) = call(&mut other, "describe_project", json!({}));
        assert!(!err && text.contains("Orders"), "{text}");
        // It is the project the app would open next.
        assert_eq!(local.state().last.as_deref(), Some("orders-demo"));

        // An edit is kept in the working copy, and is a change the store does not have until it is saved.
        let (_, err) = call(
            &mut other,
            "patch_project",
            json!({ "operations": [{ "op": "replace", "path": "/name", "value": "Orders v2" }] }),
        );
        assert!(!err);
        let (text, err) = call(&mut other, "load_project", json!({ "project": "orders" }));
        assert!(err && text.contains("not stored"), "{text}");
        let (text, _) = call(&mut other, "save_version", json!({}));
        assert!(text.contains("version 2"), "{text}");
        let (text, err) = call(
            &mut other,
            "load_project",
            json!({ "project": "orders", "version": 1 }),
        );
        assert!(!err && text.contains("version 1"), "{text}");
        let (text, _) = call(&mut other, "get_project", json!({}));
        assert!(text.contains("\"name\": \"Orders Demo\""), "{text}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn serves_lines_over_a_stream() {
        let f = Fixture::new("stream");
        let input = "{\"id\":1,\"method\":\"ping\"}\n\n{\"method\":\"notifications/initialized\"}\nnot json\n";
        let mut out = Vec::new();
        serve(f.file.as_path(), input.as_bytes(), &mut out).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["result"], json!({}));
        assert_eq!(lines[1]["error"]["code"], PARSE_ERROR);
    }

    #[test]
    fn describes_and_validates_the_saved_project() {
        let f = Fixture::new("describe");
        let (outline, err) = f.call("describe_project", json!({}));
        assert!(!err);
        assert!(outline.contains("\"Orders\"") && outline.contains("GET /orders/{order_id}"));
        // Step ids are listed, so that a selector like steps/id=h4 can be written without get_project.
        assert!(outline.contains("[h6 sql, h4 respond]"), "{outline}");
        let (report, err) = f.call("validate", json!({}));
        assert!(!err);
        assert!(report.starts_with("0 error(s)"), "{report}");
    }

    #[test]
    fn the_outline_shows_jobs_constraints_and_idempotent_consumers() {
        let f = Fixture::new("outline-showcase");
        save_project(&f.file, &sb_model::sample::showcase()).unwrap();
        let (outline, err) = f.call("describe_project", json!({}));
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
        let (text, err) = f.call("get_example_project", json!({}));
        assert!(!err);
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
            "objectPut",
            "cacheGet",
            "cacheSet",
            "cacheUpdate",
            "cacheDelete",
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
            "patch_project",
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
        let edit = |ops: Value| f.call("patch_project", json!({ "operations": ops })).0;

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
            "patch_project",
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
            "patch_project",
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
        let (list, err) = f.call("get_schema", json!({}));
        assert!(!err);
        assert!(list.contains("\nStep: One block of a handler"), "{list}");
        // Every line is one whole sentence, not a doc comment cut at the line wrap.
        assert!(list.lines().skip(1).all(|l| !l.ends_with(':')), "{list}");

        let (step, err) = f.call("get_schema", json!({ "definition": "Step" }));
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

        let (text, err) = f.call("get_schema", json!({ "definition": "Nope" }));
        assert!(err);
        assert!(text.contains("known:") && text.contains("Step"), "{text}");
    }

    #[test]
    fn selectors_address_items_by_name_or_id_instead_of_by_index() {
        let f = Fixture::new("selectors");
        let (text, err) = f.call("patch_project", json!({ "operations": [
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
        let (text, err) = f.call("patch_project", json!({ "operations": [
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
        let (text, err) = f.call("set_project", json!({ "project": doc }));
        assert!(!err, "{text}");
        assert!(
            text.contains("WARNING") && text.contains("/bogusOption"),
            "{text}"
        );
        assert!(!text.contains("/flag"), "{text}");
        let (text, _) = f.call(
            "set_project",
            json!({ "project": serde_json::to_value(Project::new("P")).unwrap() }),
        );
        assert!(!text.contains("WARNING"), "{text}");
    }

    #[test]
    fn project_and_operations_can_come_from_files() {
        let f = Fixture::new("fromfile");
        let dir = f.file.parent().unwrap().to_path_buf();
        let whole = dir.join("whole.json");
        std::fs::write(
            &whole,
            serde_json::to_string(&Project::new("DuFichier")).unwrap(),
        )
        .unwrap();
        let (text, err) = f.call("set_project", json!({ "path": whole.to_str().unwrap() }));
        assert!(!err, "{text}");
        assert_eq!(load_project(&f.file).unwrap().name, "DuFichier");

        let ops = dir.join("ops.json");
        std::fs::write(
            &ops,
            r#"[{"op":"replace","path":"/name","value_path":"NAME"}]"#
                .replace("NAME", dir.join("name.json").to_str().unwrap()),
        )
        .unwrap();
        std::fs::write(dir.join("name.json"), r#""Renomme""#).unwrap();
        let (text, err) = f.call(
            "patch_project",
            json!({ "operations_path": ops.to_str().unwrap() }),
        );
        assert!(!err, "{text}");
        assert_eq!(load_project(&f.file).unwrap().name, "Renomme");

        let (_, err) = f.call("set_project", json!({ "path": "/nonexistent/x.json" }));
        assert!(err);
    }

    #[test]
    fn set_project_replaces_the_file() {
        let f = Fixture::new("set");
        let empty = serde_json::to_value(Project::new("Vide")).unwrap();
        let (text, err) = f.call("set_project", json!({ "project": empty }));
        assert!(!err, "{text}");
        assert_eq!(load_project(&f.file).unwrap().name, "Vide");
    }

    #[test]
    fn generated_files_can_be_listed_read_and_exported() {
        let f = Fixture::new("gen");
        let (list, err) = f.call("list_generated_files", json!({}));
        assert!(!err);
        assert!(list.lines().any(|l| l == "contracts/src/lib.rs"), "{list}");
        let (content, err) = f.call(
            "read_generated_file",
            json!({ "path": "contracts/src/lib.rs" }),
        );
        assert!(!err && content.contains("pub"), "{content}");
        assert!(
            f.call("read_generated_file", json!({ "path": "nope.rs" }))
                .1
        );

        let out = f.dir.join("out");
        let (text, err) = f.call("export_code", json!({ "dir": out.display().to_string() }));
        assert!(!err, "{text}");
        assert!(out.join("Cargo.toml").exists());
    }

    #[test]
    fn generation_tools_refuse_a_project_with_errors() {
        let f = Fixture::new("blocked");
        f.call("patch_project", json!({ "operations": [{ "op": "replace", "path": "/topics/0/message", "value": "Nope" }] }));
        let (text, err) = f.call("list_generated_files", json!({}));
        assert!(err);
        assert!(text.contains("has errors"), "{text}");
    }

    #[test]
    fn unknown_tool_is_a_protocol_error_and_a_missing_file_a_tool_error() {
        let f = Fixture::new("unknown");
        let reply = handle(
            &f.file,
            &json!({ "id": 1, "method": "tools/call", "params": { "name": "nope" } }),
        )
        .unwrap();
        assert_eq!(reply["error"]["code"], INVALID_PARAMS);
        fs::remove_file(&f.file).unwrap();
        let (text, err) = f.call("get_project", json!({}));
        assert!(err);
        assert!(text.contains("cannot read"), "{text}");
    }

    #[test]
    fn the_fiftieth_call_asks_the_agent_for_a_report_and_submit_report_files_it() {
        let f = Fixture::new("report");
        let answer = |f: &Fixture| {
            handle(&f.file, &json!({ "id": 1, "method": "tools/call", "params": { "name": "describe_project", "arguments": {} } })).unwrap()
        };
        for call in 1..crate::feedback::REPORT_EVERY {
            let reply = answer(&f);
            assert_eq!(
                reply["result"]["content"].as_array().unwrap().len(),
                1,
                "call {call}"
            );
        }
        let fiftieth = answer(&f);
        let content = fiftieth["result"]["content"].as_array().unwrap();
        assert_eq!(content.len(), 2);
        assert!(
            content[1]["text"]
                .as_str()
                .unwrap()
                .contains("submit_report")
        );

        let (text, err) = f.call(
            "submit_report",
            json!({ "suggestions": [{ "title": "Blocking task block", "details": "spawn_blocking for password hashing" }] }),
        );
        assert!(!err, "{text}");
        let feedback = crate::feedback::load(&f.file).unwrap();
        assert_eq!(feedback.reports.len(), 1);
        // Answering the request does not count as an interaction, and the next request is 50 calls away.
        assert_eq!(feedback.interactions, 0);
        assert_eq!(answer(&f)["result"]["content"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn an_invalid_report_is_a_tool_error_the_agent_can_fix() {
        let f = Fixture::new("badreport");
        let (text, err) = f.call("submit_report", json!({ "suggestions": [] }));
        assert!(err);
        assert!(text.contains("suggestions"), "{text}");
    }

    #[test]
    fn entries_are_named_after_the_project_file() {
        assert_eq!(
            server_name(Path::new("/w/Mon Projet.sb.json")),
            "service-builder-mon-projet"
        );
        assert_eq!(
            server_name(Path::new("/w/demo.json")),
            "service-builder-demo"
        );
    }

    #[test]
    fn activation_cycle_keeps_other_servers_and_detects_a_moved_app() {
        let f = Fixture::new("activation");
        let path = config_path(&f.file);
        fs::write(
            &path,
            r#"{ "mcpServers": { "other": { "command": "x" } }, "keep": 1 }"#,
        )
        .unwrap();

        assert_eq!(
            activation(&f.file, "/opt/sb").unwrap().state,
            EntryState::Off
        );
        assert_eq!(enable(&f.file, "/opt/sb").unwrap().state, EntryState::On);
        let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["keep"], 1);
        assert_eq!(written["mcpServers"]["other"]["command"], "x");
        let entry = &written["mcpServers"]["service-builder-orders"];
        assert_eq!(entry["command"], "/opt/sb");
        assert_eq!(entry["args"], json!(["mcp", f.file.display().to_string()]));

        assert_eq!(
            activation(&f.file, "/moved/sb").unwrap().state,
            EntryState::Stale
        );
        assert_eq!(enable(&f.file, "/moved/sb").unwrap().state, EntryState::On);

        assert_eq!(
            disable(&f.file, "/moved/sb").unwrap().state,
            EntryState::Off
        );
        let after: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after["mcpServers"], json!({ "other": { "command": "x" } }));
    }

    #[test]
    fn activation_creates_the_file_and_refuses_to_clobber_garbage() {
        let f = Fixture::new("garbage");
        assert_eq!(enable(&f.file, "/opt/sb").unwrap().state, EntryState::On);
        fs::write(config_path(&f.file), "{ not json").unwrap();
        assert!(
            enable(&f.file, "/opt/sb")
                .unwrap_err()
                .contains("not a JSON object")
        );
        assert_eq!(
            fs::read_to_string(config_path(&f.file)).unwrap(),
            "{ not json"
        );
    }
}
