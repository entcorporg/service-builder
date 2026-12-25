//! The `sb` commands: everything Service Builder does without a window, for agents, scripts and CI.
//!
//! An agent needs no configuration: it runs `sb describe`, `sb patch`, `sb validate`... as any other shell command,
//! and `sb kit` hands it the markdown files (agents, skills, rules, commands) that tell how. The desktop program
//! answers the same commands (`service-builder describe`), so one installed file is enough.
//!
//! A command works on the project given with `-p <file>` (or `SB_PROJECT`), else on the one loaded last by `sb use`
//! or opened in the app. What it answers goes to stdout, diagnostics and notes to stderr. Exit code: 0 done,
//! 1 the project has errors (`validate`), 2 the command failed.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use sb_model::{Project, Severity};

use crate::{agent, feedback, kit};

/// A command as the usage text and the desktop app list it.
#[derive(Debug, Clone, Copy)]
pub struct Command {
    pub name: &'static str,
    /// What follows the name on the command line.
    pub args: &'static str,
    pub about: &'static str,
}

pub const COMMANDS: &[Command] = &[
    Command {
        name: "projects",
        args: "[query]",
        about: "Lists the projects of the S3 store and the ones opened on this machine: id, name, latest version, date, where it is.",
    },
    Command {
        name: "use",
        args: "<id|name> [--version N] [--discard-local]",
        about: "Makes a project the one the other commands work on, and the one the window shows (with several windows, the one that showed the project left). Refuses to overwrite changes that were not stored, unless --discard-local.",
    },
    Command {
        name: "describe",
        args: "",
        about: "Outline of the project: messages, topics, and for each service its RPCs, routes, tables, consumers and jobs, with the id and type of each step. Start here.",
    },
    Command {
        name: "get",
        args: "[pointer]",
        about: "The project as JSON, or only the part a pointer designates: /services/name=Orders/routes/name=get_order.",
    },
    Command {
        name: "schema",
        args: "[definition]",
        about: "JSON Schema of the project file. Without a name, the list of definitions; with one (Step, Expr, Condition...), that definition and the ones it references.",
    },
    Command {
        name: "sample",
        args: "[showcase]",
        about: "A valid example project as JSON; `showcase` shows every kind of step and feature, to copy the structure from.",
    },
    Command {
        name: "patch",
        args: "<op> <path> [value] | <ops.json> | '<json>' | -",
        about: "Edits the project with JSON Patch operations (add, replace, remove, insert_before, insert_after, move, copy) on pointers that select items by name or id, validates once and saves. All or nothing.",
    },
    Command {
        name: "set",
        args: "<project.json> | -",
        about: "Replaces the whole project with the given JSON, validates it and saves it. Prefer patch for small edits.",
    },
    Command {
        name: "validate",
        args: "[project.json]",
        about: "Diagnostics of the project. Errors block code generation (exit code 1); warnings do not.",
    },
    Command {
        name: "files",
        args: "",
        about: "Paths of the files the project generates. Fails while the project has errors.",
    },
    Command {
        name: "cat",
        args: "<generated/path>",
        about: "Content of one generated file, by the path `files` lists.",
    },
    Command {
        name: "generate",
        args: "[project.json] <dir>",
        about: "Writes the generated Cargo workspace into a directory (empty, or a previous export: the generated files the project no longer makes are deleted, and listed).",
    },
    Command {
        name: "infra",
        args: "[project.json] <dir> [--overwrite]",
        about: "Writes what runs the services in containers: docker-compose.yml, the override, Traefik, Garage. A file edited by hand is kept (new content in <file>.sb-new) unless --overwrite.",
    },
    Command {
        name: "versions",
        args: "",
        about: "The stored versions of the project in the S3 store, the newest first.",
    },
    Command {
        name: "save",
        args: "",
        about: "Stores the project in the S3 store as a new version (nothing if it did not change). Edits only reach the working copy until then.",
    },
    Command {
        name: "pull",
        args: "<id> [version]",
        about: "Fetches a project of the store into its working file and prints the path.",
    },
    Command {
        name: "push",
        args: "<project.json>",
        about: "Stores a project file as a new version (nothing if it did not change).",
    },
    Command {
        name: "analyze",
        args: "",
        about: "Project JSON on stdin, analysis JSON (diagnostics and generated files) on stdout.",
    },
    Command {
        name: "report",
        args: "<title> [details] [--summary text] | <report.json> | -",
        about: "Tells the Service Builder maintainers what is missing. The user reads the report and decides whether it becomes a GitHub issue: no project names, secrets or file contents.",
    },
    Command {
        name: "kit",
        args: "[list | show <kind>[/<name>] | install [dir]]",
        about: "The markdown files that teach an agent to use these commands: agents, skills, rules and slash commands. `install` writes them into <dir>/.claude.",
    },
];

/// Whether a first argument of the desktop program asks for a command rather than names a project file to open.
pub fn is_command(word: &str) -> bool {
    matches!(word, "help" | "--help" | "-h") || COMMANDS.iter().any(|c| c.name == word)
}

pub fn usage() -> String {
    let mut text = String::from("usage: sb <command> [-p project.json]\n");
    for c in COMMANDS {
        text.push_str(format!("\n  sb {} {}", c.name, c.args).trim_end());
        text.push_str(&format!("\n      {}\n", c.about));
    }
    text.push_str(
        "\nWithout -p (or SB_PROJECT), a command works on the project loaded last: `sb use <id>`, or the one open in the app.\n\
         Agents: `sb kit install` writes the agents, skills, rules and commands that explain all this into ./.claude.",
    );
    text
}

/// What a command answered.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// For stdout.
    pub out: String,
    /// For stderr: diagnostics and notes that are not the answer.
    pub err: String,
    /// 0, or 1 when the project has errors.
    pub code: u8,
}

fn out(text: impl Into<String>) -> Result<Done, String> {
    Ok(Done {
        out: text.into(),
        ..Default::default()
    })
}

/// Runs the command line of the process and returns its exit code.
pub fn run(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match execute(&args, &mut std::io::stdin().lock()) {
        Ok(done) => {
            if !done.err.is_empty() {
                eprintln!("{}", done.err);
            }
            if !done.out.is_empty() {
                // A reader that closed the pipe (`sb get | head`) is not a failure.
                let _ = writeln!(std::io::stdout().lock(), "{}", done.out);
            }
            ExitCode::from(done.code)
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

/// Removes `name value` from the arguments and returns the value.
fn take_option<'a>(args: &mut Vec<&'a str>, names: &[&str]) -> Result<Option<&'a str>, String> {
    let Some(at) = args.iter().position(|a| names.contains(a)) else {
        return Ok(None);
    };
    if at + 1 >= args.len() {
        return Err(format!("{} needs a value", args[at]));
    }
    let value = args.remove(at + 1);
    args.remove(at);
    Ok(Some(value))
}

fn take_flag(args: &mut Vec<&str>, name: &str) -> bool {
    match args.iter().position(|a| *a == name) {
        Some(at) => {
            args.remove(at);
            true
        }
        None => false,
    }
}

fn read_all(stdin: &mut dyn Read) -> Result<String, String> {
    let mut text = String::new();
    stdin.read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// JSON given on the command line: `-` reads stdin, text that starts like JSON is the JSON, anything else is a file.
fn json_input(arg: &str, stdin: &mut dyn Read) -> Result<Value, String> {
    if arg == "-" {
        return serde_json::from_str(&read_all(stdin)?)
            .map_err(|e| format!("stdin is not valid JSON: {e}"));
    }
    if arg.trim_start().starts_with(['[', '{']) {
        return serde_json::from_str(arg).map_err(|e| format!("not valid JSON: {e}"));
    }
    agent::read_json_file(arg)
}

/// The value of a one-line patch: `@file.json`, `-` (stdin), JSON, or failing that the text itself.
fn value_arg(arg: &str, stdin: &mut dyn Read) -> Result<Value, String> {
    if let Some(file) = arg.strip_prefix('@') {
        return agent::read_json_file(file);
    }
    if arg == "-" {
        return json_input(arg, stdin);
    }
    Ok(serde_json::from_str(arg).unwrap_or_else(|_| Value::String(arg.to_string())))
}

const PATCH_USAGE: &str = "usage:
  sb patch replace <path> <value>          (also add, insert_before, insert_after)
  sb patch remove <path>
  sb patch move <from> <path>              (also copy)
  sb patch <ops.json> | '<json array>' | - (several operations at once, all or nothing)
a value is JSON, @file.json, - (stdin), or plain text for a string; a path is a JSON pointer whose array segments
may be key=value: /services/name=Orders/rpcs/name=CreateOrder/steps/id=h2";

fn operations(args: &[&str], stdin: &mut dyn Read) -> Result<Vec<Value>, String> {
    match args {
        ["remove", path] => Ok(vec![json!({ "op": "remove", "path": path })]),
        [op @ ("move" | "copy"), from, path] => {
            Ok(vec![json!({ "op": op, "from": from, "path": path })])
        }
        [
            op @ ("add" | "replace" | "insert_before" | "insert_after"),
            path,
            value,
        ] => Ok(vec![
            json!({ "op": op, "path": path, "value": value_arg(value, stdin)? }),
        ]),
        [one] => match json_input(one, stdin)? {
            Value::Array(operations) => Ok(operations),
            operation @ Value::Object(_) => Ok(vec![operation]),
            _ => Err("the operations must be a JSON array (or one operation object)".into()),
        },
        _ => Err(PATCH_USAGE.into()),
    }
}

fn report_args(
    args: &[&str],
    summary: Option<&str>,
    stdin: &mut dyn Read,
) -> Result<Value, String> {
    let mut report = match args {
        [one] if *one == "-" || one.trim_start().starts_with('{') || one.ends_with(".json") => {
            json_input(one, stdin)?
        }
        [title] => json!({ "suggestions": [{ "title": title }] }),
        [title, details] => json!({ "suggestions": [{ "title": title, "details": details }] }),
        _ => {
            return Err(
                "usage: sb report <title> [details] [--summary text] | <report.json> | -\n\
                 a report file is { \"summary\": \"...\", \"suggestions\": [{ \"title\": \"...\", \"details\": \"...\" }] } (1 to 5 suggestions)"
                    .into(),
            );
        }
    };
    if let Some(summary) = summary {
        report["summary"] = json!(summary);
    }
    Ok(report)
}

fn diagnostics_text(diagnostics: &[sb_model::Diagnostic]) -> String {
    diagnostics
        .iter()
        .map(|d| {
            let level = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            format!("{level}[{}] {}: {}", d.code, d.path, d.message)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One command: what it prints, or why it failed.
pub fn execute(args: &[&str], stdin: &mut dyn Read) -> Result<Done, String> {
    let mut args = args.to_vec();
    let explicit = take_option(&mut args, &["-p", "--project"])?
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("SB_PROJECT")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        });
    // The project a command works on: the one given, else the one loaded last.
    let project = || match &explicit {
        Some(path) => Ok(path.clone()),
        None => agent::current(),
    };
    // Every few commands the agent is asked, next to the answer, for a feedback report.
    let asked = |path: &Path, text: String| {
        let mut done = Done {
            out: text,
            ..Default::default()
        };
        if feedback::tick(path) {
            done.err = feedback::request_text();
        }
        Ok(done)
    };

    // `sb <command> --help` says how the command is used and does nothing else: a flag is never
    // taken for a title, a file or an identifier.
    if let [name, rest @ ..] = args.as_slice()
        && rest.iter().any(|a| matches!(*a, "--help" | "-h"))
        && let Some(c) = COMMANDS.iter().find(|c| c.name == *name)
    {
        return out(format!("usage: sb {} {}\n{}", c.name, c.args, c.about));
    }

    match args.as_slice() {
        [] | ["help" | "--help" | "-h"] => out(usage()),

        ["projects"] => projects(""),
        ["projects", query] => projects(query),
        ["use", ..] => {
            let version = match take_option(&mut args, &["--version"])? {
                Some(v) => Some(
                    v.parse::<u32>()
                        .map_err(|_| format!("{v} is not a version number"))?,
                ),
                None => None,
            };
            let discard = take_flag(&mut args, "--discard-local");
            if args.len() < 2 {
                return Err("usage: sb use <id|name> [--version N] [--discard-local]".into());
            }
            out(agent::use_project(&args[1..].join(" "), version, discard)?)
        }
        ["versions"] => out(agent::versions(&project()?)?),
        ["save"] => out(agent::save_version(&project()?)?),

        ["describe"] => {
            let path = project()?;
            asked(&path, agent::describe(&path)?)
        }
        ["get"] | ["get", _] => {
            let path = project()?;
            asked(&path, agent::get(&path, args.get(1).copied())?)
        }
        ["schema"] => out(agent::schema(None)?),
        ["schema", definition] => out(agent::schema(Some(definition))?),
        ["sample"] => to_json(&sb_model::sample::orders()),
        // Every feature at once: the project to copy a structure from, and to try the generator on.
        ["sample", "showcase"] => to_json(&sb_model::sample::showcase()),

        ["patch", rest @ ..] => {
            let operations = operations(rest, stdin)?;
            let path = project()?;
            asked(&path, agent::patch(&path, &operations)?)
        }
        ["set", input] => {
            let document = json_input(input, stdin)?;
            let path = project()?;
            asked(&path, agent::set(&path, document)?)
        }
        ["validate"] | ["validate", _] => {
            let path = match args.get(1) {
                Some(file) => PathBuf::from(file),
                None => project()?,
            };
            let (report, errors) = agent::validate(&path)?;
            Ok(Done {
                out: report,
                err: String::new(),
                code: u8::from(errors),
            })
        }
        ["files"] => {
            let path = project()?;
            asked(&path, agent::generated_files(&path)?)
        }
        ["cat", wanted] => {
            let path = project()?;
            asked(&path, agent::generated_file(&path, wanted)?)
        }
        ["generate", rest @ ..] if matches!(rest.len(), 1 | 2) => {
            let (path, dir) = file_and_dir(rest, &project)?;
            let project = crate::load_project(&path)?;
            let diagnostics = sb_codegen::diagnose(&project);
            let report = crate::export_project(&project, &dir)?;
            let mut text = format!("wrote {} files to {}", report.files, report.dir);
            if !report.removed.is_empty() {
                text.push_str(&format!(
                    "\nremoved {} generated file(s) the project no longer makes:",
                    report.removed.len()
                ));
                for path in &report.removed {
                    text.push_str(&format!("\n  {path}"));
                }
            }
            Ok(Done {
                out: text,
                err: diagnostics_text(&diagnostics),
                code: 0,
            })
        }
        ["infra", rest @ ..]
            if matches!(rest.iter().filter(|a| **a != "--overwrite").count(), 1 | 2) =>
        {
            let overwrite = rest.contains(&"--overwrite");
            let mut rest = rest.to_vec();
            rest.retain(|a| *a != "--overwrite");
            let (path, dir) = file_and_dir(&rest, &project)?;
            let project = crate::load_project(&path)?;
            let diagnostics = sb_codegen::diagnose(&project);
            let report = crate::infra::export_infra(&project, &dir, overwrite)?;
            let mut text: Vec<String> = report
                .files
                .iter()
                .map(|f| format!("{}/{f}", report.dir))
                .collect();
            text.push("start it from the folder of the code export with:".into());
            for command in sb_codegen::pods::manual_commands(&project, "docker") {
                text.push(format!("  {command}"));
            }
            let mut err = diagnostics_text(&diagnostics);
            if !report.unread.is_empty() {
                err.push_str(&format!(
                    "\nwarning: in {} but read by no service, so given to none: {}",
                    project.pods.env_file.trim(),
                    report.unread.join(", ")
                ));
            }
            if !report.kept.is_empty() {
                err.push_str(&format!(
                    "\nwarning: edited by hand, not replaced: {}\nmerge each `<file>.sb-new` into its file then \
                     delete it, or run again with --overwrite (the files are copied to `<file>.sb-old`)",
                    report.kept.join(", ")
                ));
            }
            Ok(Done {
                out: text.join("\n"),
                err,
                code: 0,
            })
        }

        ["pull", id] => pull(id, None),
        ["pull", id, version] => pull(
            id,
            Some(
                version
                    .parse()
                    .map_err(|_| format!("{version} is not a version number"))?,
            ),
        ),
        ["push", file] => {
            let pushed = crate::store::push_file(Path::new(file))?;
            out(if pushed.created {
                format!("version {} stored", pushed.version)
            } else {
                format!("unchanged: version {}", pushed.version)
            })
        }
        ["analyze"] => {
            let project: Project = serde_json::from_str(&read_all(stdin)?)
                .map_err(|e| format!("invalid project: {e}"))?;
            out(serde_json::to_string(&crate::analyze(&project)).map_err(|e| e.to_string())?)
        }

        ["report", ..] => {
            let summary = take_option(&mut args, &["--summary"])?;
            let report = report_args(&args[1..], summary, stdin)?;
            out(feedback::submit(&project()?, &report)?)
        }

        ["kit"] | ["kit", "list"] => out(kit::list()),
        ["kit", "show", what] => out(kit::show(what)?),
        ["kit", "install"] => out(kit::install(Path::new("."))?),
        ["kit", "install", dir] => out(kit::install(Path::new(dir))?),

        [name, ..] => match COMMANDS.iter().find(|c| c.name == *name) {
            Some(c) => Err(format!("usage: sb {} {}\n{}", c.name, c.args, c.about)),
            None => Err(format!(
                "unknown command {name}; `sb help` lists the commands"
            )),
        },
    }
}

fn to_json(project: &Project) -> Result<Done, String> {
    out(serde_json::to_string_pretty(project).map_err(|e| e.to_string())?)
}

/// `<dir>` on the current project, or `<project.json> <dir>`.
fn file_and_dir(
    rest: &[&str],
    project: &dyn Fn() -> Result<PathBuf, String>,
) -> Result<(PathBuf, PathBuf), String> {
    match rest {
        [dir] => Ok((project()?, PathBuf::from(dir))),
        [file, dir] => Ok((PathBuf::from(file), PathBuf::from(dir))),
        _ => unreachable!("checked by the caller"),
    }
}

fn projects(query: &str) -> Result<Done, String> {
    let found = crate::store::Store::system().search(query);
    let lines: Vec<String> = found
        .projects
        .iter()
        .map(|p| {
            format!(
                "{}\t{}\tv{}\t{}\t{}",
                p.id,
                p.name,
                p.version.map_or("-".into(), |v| v.to_string()),
                p.updated_at,
                p.source
            )
        })
        .collect();
    let mut notes = Vec::new();
    if let Some(e) = found.bucket_error {
        if lines.is_empty() {
            return Err(e);
        }
        notes.push(format!(
            "warning: the S3 store could not be read ({e}): only the projects opened on this machine are listed"
        ));
    }
    if lines.is_empty() {
        notes.push(match query {
            "" => "no project yet".to_string(),
            q => format!("no project matches \"{q}\""),
        });
    }
    Ok(Done {
        out: lines.join("\n"),
        err: notes.join("\n"),
        code: 0,
    })
}

fn pull(id: &str, version: Option<u32>) -> Result<Done, String> {
    let pulled = crate::store::pull(id, version, false)?;
    out(pulled.path.display().to_string())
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
            let dir = std::env::temp_dir().join(format!("sb-cli-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join("orders.sb.json");
            crate::save_project(&file, &sb_model::sample::orders()).unwrap();
            Fixture { dir, file }
        }

        /// Runs `sb <args> -p <the project>` with `stdin`.
        fn run_with(&self, args: &[&str], stdin: &str) -> Result<Done, String> {
            let mut all = args.to_vec();
            let file = self.file.to_str().unwrap();
            all.extend(["-p", file]);
            execute(&all, &mut stdin.as_bytes())
        }

        fn run(&self, args: &[&str]) -> Result<Done, String> {
            self.run_with(args, "")
        }

        fn name(&self) -> String {
            crate::load_project(&self.file).unwrap().name
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn usage_lists_every_command_and_each_one_is_recognised() {
        let text = execute(&[], &mut "".as_bytes()).unwrap().out;
        for c in COMMANDS {
            assert!(text.contains(&format!("\n  sb {}", c.name)), "{}", c.name);
            assert!(is_command(c.name) && !c.about.is_empty());
            // A command with the wrong arguments says how it is used, not that it is unknown.
            let wrong = execute(&[c.name, "a", "b", "c", "d", "e"], &mut "".as_bytes());
            assert!(
                !wrong.is_err_and(|e| e.contains("unknown command")),
                "{}",
                c.name
            );
        }
        assert!(!is_command("orders.sb.json"));
        let unknown = execute(&["mcp"], &mut "".as_bytes()).unwrap_err();
        assert!(unknown.contains("unknown command mcp"), "{unknown}");
    }

    #[test]
    fn reads_the_project_whole_or_by_pointer() {
        let f = Fixture::new("read");
        let outline = f.run(&["describe"]).unwrap().out;
        assert!(outline.contains("GET /orders/{order_id}"), "{outline}");
        let whole = f.run(&["get"]).unwrap().out;
        assert!(whole.contains("\"services\""));
        let route = f
            .run(&["get", "/services/name=Orders/routes/name=get_order"])
            .unwrap()
            .out;
        assert!(
            route.contains("\"name\": \"get_order\"") && !route.contains("\"services\""),
            "{route}"
        );
        let missing = f.run(&["get", "/services/name=Nope"]).unwrap_err();
        assert!(missing.contains("no item has name=Nope"), "{missing}");
        // The option may come first, and the schema and the sample need no project at all.
        let file = f.file.to_str().unwrap();
        assert!(execute(&["-p", file, "describe"], &mut "".as_bytes()).is_ok());
        assert!(
            execute(&["schema", "Step"], &mut "".as_bytes())
                .unwrap()
                .out
                .contains("$defs")
        );
        assert!(
            execute(&["sample", "showcase"], &mut "".as_bytes())
                .unwrap()
                .out
                .contains("\"type\": \"signJwt\"")
        );
    }

    #[test]
    fn patches_in_one_line_inline_from_stdin_and_from_a_file() {
        let f = Fixture::new("patch");
        // One line: a value that is not JSON is the text itself.
        let done = f.run(&["patch", "replace", "/name", "Renamed"]).unwrap();
        assert!(done.out.starts_with("saved"), "{}", done.out);
        assert_eq!(f.name(), "Renamed");
        f.run(&["patch", "replace", "/services/name=Orders/port", "6001"])
            .unwrap();
        assert!(
            f.run(&["get", "/services/name=Orders/port"])
                .unwrap()
                .out
                .contains("6001")
        );
        // Several operations, inline.
        f.run(&[
            "patch",
            r#"[{"op":"replace","path":"/name","value":"Inline"}]"#,
        ])
        .unwrap();
        assert_eq!(f.name(), "Inline");
        // On stdin.
        f.run_with(
            &["patch", "-"],
            r#"{"op":"replace","path":"/name","value":"Stdin"}"#,
        )
        .unwrap();
        assert_eq!(f.name(), "Stdin");
        // From files: the operations, and the value of one of them.
        let value = f.dir.join("name.json");
        fs::write(&value, r#""FromFile""#).unwrap();
        let ops = f.dir.join("ops.json");
        fs::write(
            &ops,
            json!([{ "op": "replace", "path": "/name", "value_path": value }]).to_string(),
        )
        .unwrap();
        f.run(&["patch", ops.to_str().unwrap()]).unwrap();
        assert_eq!(f.name(), "FromFile");
        f.run(&[
            "patch",
            "replace",
            "/name",
            &format!("@{}", value.display()),
        ])
        .unwrap();
        // A step moves by its id, and a failure writes nothing.
        f.run(&[
            "patch",
            "remove",
            "/services/name=Orders/routes/name=get_order/steps/id=h6",
        ])
        .unwrap();
        let before = fs::read_to_string(&f.file).unwrap();
        assert!(f.run(&["patch", "remove", "/services/99"]).is_err());
        assert!(f.run(&["patch"]).unwrap_err().contains("usage"));
        assert_eq!(fs::read_to_string(&f.file).unwrap(), before);
    }

    #[test]
    fn set_replaces_the_project_from_a_file_or_stdin() {
        let f = Fixture::new("set");
        let whole = f.dir.join("whole.json");
        fs::write(
            &whole,
            serde_json::to_string(&Project::new("FromFile")).unwrap(),
        )
        .unwrap();
        f.run(&["set", whole.to_str().unwrap()]).unwrap();
        assert_eq!(f.name(), "FromFile");
        f.run_with(
            &["set", "-"],
            &serde_json::to_string(&Project::new("FromStdin")).unwrap(),
        )
        .unwrap();
        assert_eq!(f.name(), "FromStdin");
        assert!(f.run(&["set", "/nonexistent/x.json"]).is_err());
    }

    #[test]
    fn validate_exits_with_one_while_the_project_has_errors() {
        let f = Fixture::new("validate");
        let clean = f.run(&["validate"]).unwrap();
        assert!(clean.out.starts_with("0 error(s)") && clean.code == 0);
        f.run(&["patch", "replace", "/topics/0/message", "Nope"])
            .unwrap();
        let broken = f.run(&["validate"]).unwrap();
        assert!(
            broken.out.starts_with("1 error(s)") && broken.code == 1,
            "{}",
            broken.out
        );
        // The file may also be given as it always was.
        let same = execute(&["validate", f.file.to_str().unwrap()], &mut "".as_bytes()).unwrap();
        assert_eq!(same, broken);
        assert!(f.run(&["files"]).unwrap_err().contains("has errors"));
    }

    #[test]
    fn generated_files_are_listed_read_and_written() {
        let f = Fixture::new("gen");
        let list = f.run(&["files"]).unwrap().out;
        assert!(list.lines().any(|l| l == "contracts/src/lib.rs"), "{list}");
        assert!(
            f.run(&["cat", "contracts/src/lib.rs"])
                .unwrap()
                .out
                .contains("pub")
        );
        assert!(f.run(&["cat", "nope.rs"]).unwrap_err().contains("sb files"));
        let dir = f.dir.join("out");
        let done = f.run(&["generate", dir.to_str().unwrap()]).unwrap();
        assert!(done.out.starts_with("wrote"), "{}", done.out);
        assert!(!done.out.contains("removed"), "{}", done.out);
        assert!(dir.join("Cargo.toml").exists());
        // What an earlier export left is deleted, and named.
        let old = dir.join("contracts/src/old.rs");
        std::fs::write(&old, "// @generated by service-builder.\n").unwrap();
        let done = f.run(&["generate", dir.to_str().unwrap()]).unwrap();
        let told =
            "removed 1 generated file(s) the project no longer makes:\n  contracts/src/old.rs";
        assert!(done.out.ends_with(told), "{}", done.out);
        assert!(!old.exists());
        // The form scripts already use.
        let other = f.dir.join("out2");
        execute(
            &[
                "generate",
                f.file.to_str().unwrap(),
                other.to_str().unwrap(),
            ],
            &mut "".as_bytes(),
        )
        .unwrap();
        assert!(other.join("Cargo.toml").exists());
        let infra = f.run(&["infra", dir.to_str().unwrap()]).unwrap().out;
        assert!(infra.contains("docker-compose.yml"), "{infra}");
    }

    #[test]
    fn every_few_commands_the_agent_is_asked_for_a_report_and_report_files_it() {
        let f = Fixture::new("report");
        for call in 1..feedback::REPORT_EVERY {
            assert!(f.run(&["describe"]).unwrap().err.is_empty(), "call {call}");
        }
        let due = f.run(&["describe"]).unwrap();
        assert!(due.err.contains("sb report"), "{}", due.err);
        assert!(due.out.contains("\"services\""));

        f.run(&[
            "report",
            "Blocking task block",
            "spawn_blocking for password hashing",
        ])
        .unwrap();
        f.run_with(
            &["report", "-", "--summary", "Context"],
            r#"{ "suggestions": [{ "title": "Another" }, { "title": "And one more" }] }"#,
        )
        .unwrap();
        let feedback = feedback::load(&f.file).unwrap();
        assert_eq!(feedback.reports.len(), 2);
        assert_eq!(
            feedback.reports[0].suggestions[0].details,
            "spawn_blocking for password hashing"
        );
        assert_eq!(feedback.reports[1].summary, "Context");
        assert_eq!(feedback.reports[1].suggestions.len(), 2);
        // Filing a report does not count as a command, and the next request is a full round away.
        assert_eq!(feedback.interactions, 0);
        assert!(f.run(&["describe"]).unwrap().err.is_empty());
        assert!(
            f.run(&["report", r#"{ "suggestions": [] }"#])
                .unwrap_err()
                .contains("suggestions")
        );
        assert!(f.run(&["report"]).unwrap_err().contains("usage"));

        // Asking a command for its help prints the usage and files nothing.
        for flag in ["--help", "-h"] {
            let help = f.run(&["report", flag]).unwrap();
            assert!(help.out.starts_with("usage: sb report"), "{}", help.out);
            assert!(help.err.is_empty());
        }
        assert_eq!(feedback::load(&f.file).unwrap().reports.len(), 2);
        let help = f.run(&["patch", "--help"]).unwrap();
        assert!(help.out.starts_with("usage: sb patch"), "{}", help.out);
    }

    #[test]
    fn a_missing_project_file_is_an_error_that_says_so() {
        let f = Fixture::new("missing");
        fs::remove_file(&f.file).unwrap();
        assert!(f.run(&["get"]).unwrap_err().contains("cannot read"));
    }

    #[test]
    fn the_kit_is_listed_shown_and_installed() {
        let f = Fixture::new("kit");
        let list = execute(&["kit"], &mut "".as_bytes()).unwrap().out;
        assert!(list.contains("skills/service-builder-cli"), "{list}");
        let skill = execute(
            &["kit", "show", "skills/service-builder-cli"],
            &mut "".as_bytes(),
        )
        .unwrap()
        .out;
        assert!(skill.starts_with("---\nname: service-builder-cli"));
        let done = execute(
            &["kit", "install", f.dir.to_str().unwrap()],
            &mut "".as_bytes(),
        )
        .unwrap();
        assert!(done.out.contains("written"), "{}", done.out);
        assert!(
            f.dir
                .join(".claude/skills/service-builder-cli/SKILL.md")
                .is_file()
        );
    }
}
