//! The markdown files that teach an agent to drive Service Builder with the `sb` commands: sub-agents, skills, rules
//! and slash commands, in the layout Claude Code reads from `.claude/` (other harnesses read the same files, or take
//! them from `sb kit show`). They ship inside the program, so they always describe the commands of this very build.

use std::fs;
use std::path::Path;

/// One markdown file of the kit.
#[derive(Debug, Clone, Copy)]
pub struct Doc {
    /// `agents`, `skills`, `rules` or `commands`.
    pub kind: &'static str,
    pub name: &'static str,
    /// Where it goes under `.claude/`.
    pub path: &'static str,
    pub content: &'static str,
}

macro_rules! doc {
    ($kind:literal, $name:literal, $path:literal) => {
        Doc {
            kind: $kind,
            name: $name,
            path: $path,
            content: include_str!(concat!("../kit/", $path)),
        }
    };
}

pub const DOCS: &[Doc] = &[
    doc!(
        "agents",
        "service-builder-architect",
        "agents/service-builder-architect.md"
    ),
    doc!(
        "agents",
        "service-builder-reviewer",
        "agents/service-builder-reviewer.md"
    ),
    doc!(
        "skills",
        "service-builder-cli",
        "skills/service-builder-cli/SKILL.md"
    ),
    doc!(
        "skills",
        "service-builder-patching",
        "skills/service-builder-patching/SKILL.md"
    ),
    doc!(
        "skills",
        "service-builder-modeling",
        "skills/service-builder-modeling/SKILL.md"
    ),
    doc!("rules", "service-builder", "rules/service-builder.md"),
    doc!("commands", "sb-edit", "commands/sb-edit.md"),
    doc!("commands", "sb-review", "commands/sb-review.md"),
    doc!("commands", "sb-export", "commands/sb-export.md"),
];

impl Doc {
    /// What it is for: the `description` of its front matter, or its title.
    pub fn about(&self) -> &'static str {
        let mut lines = self.content.lines();
        if lines.next() == Some("---") {
            for line in lines.by_ref().take_while(|l| *l != "---") {
                if let Some(text) = line.strip_prefix("description:") {
                    return text.trim();
                }
            }
        }
        self.content
            .lines()
            .find_map(|l| l.strip_prefix("# "))
            .unwrap_or("")
    }
}

/// `kind/name` and what each file is for, one per line.
pub fn list() -> String {
    let mut text: Vec<String> = DOCS
        .iter()
        .map(|d| format!("{}/{}\t{}", d.kind, d.name, d.about()))
        .collect();
    text.push(
        "\n`sb kit show <kind>/<name>` prints one, `sb kit show <kind>` every one of a kind, \
         `sb kit install [dir]` writes them all into <dir>/.claude."
            .into(),
    );
    text.join("\n")
}

/// One file (`skills/service-builder-cli`, or its name alone), or every file of a kind.
pub fn show(what: &str) -> Result<String, String> {
    let what = what.trim_end_matches(".md").trim_end_matches("/SKILL");
    if let Some(doc) = DOCS
        .iter()
        .find(|d| format!("{}/{}", d.kind, d.name) == what || d.name == what)
    {
        return Ok(doc.content.trim_end().to_string());
    }
    let of_kind: Vec<&str> = DOCS
        .iter()
        .filter(|d| d.kind == what)
        .map(|d| d.content.trim_end())
        .collect();
    if of_kind.is_empty() {
        return Err(format!("no {what} in the kit; `sb kit` lists it"));
    }
    Ok(of_kind.join("\n\n"))
}

/// Writes every file under `<dir>/.claude/`, over a previous install, and says what changed.
pub fn install(dir: &Path) -> Result<String, String> {
    let root = dir.join(".claude");
    let mut lines = Vec::new();
    for doc in DOCS {
        let path = root.join(doc.path);
        let state = match fs::read_to_string(&path) {
            Ok(existing) if existing == doc.content => "unchanged",
            Ok(_) => "updated",
            Err(_) => "written",
        };
        if state != "unchanged" {
            let fail = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
            fs::create_dir_all(path.parent().expect("a doc is in a folder")).map_err(fail)?;
            fs::write(&path, doc.content).map_err(fail)?;
        }
        lines.push(format!("{state}\t{}", path.display()));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_doc_is_named_described_and_only_cites_commands_that_exist() {
        for doc in DOCS {
            assert!(!doc.about().is_empty(), "{}", doc.path);
            // Agents and skills carry the front matter the harness reads; their name is the file's.
            if matches!(doc.kind, "agents" | "skills") {
                assert!(
                    doc.content
                        .starts_with(&format!("---\nname: {}\n", doc.name)),
                    "{}",
                    doc.path
                );
            }
            // Text in backticks that starts with `sb ` is a command line: its command must exist.
            for cited in doc.content.split('`').skip(1).step_by(2) {
                for line in cited.lines() {
                    let mut words = line.split_whitespace();
                    if words.next() == Some("sb")
                        && let Some(name) = words.next()
                    {
                        assert!(
                            crate::cli::COMMANDS.iter().any(|c| c.name == name),
                            "{} cites `sb {name}`, which is not a command",
                            doc.path
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn install_writes_then_leaves_alone_then_updates() {
        let dir = std::env::temp_dir().join(format!("sb-kit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let first = install(&dir).unwrap();
        assert_eq!(first.matches("written").count(), DOCS.len());
        assert!(
            install(&dir)
                .unwrap()
                .lines()
                .all(|l| l.starts_with("unchanged"))
        );
        let rule = dir.join(".claude/rules/service-builder.md");
        fs::write(&rule, "edited").unwrap();
        assert_eq!(install(&dir).unwrap().matches("updated").count(), 1);
        assert_eq!(fs::read_to_string(&rule).unwrap(), DOCS[5].content);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn show_takes_a_file_a_name_or_a_kind() {
        assert_eq!(
            show("skills/service-builder-cli").unwrap(),
            show("service-builder-cli").unwrap()
        );
        assert!(show("agents").unwrap().matches("\nname: ").count() >= 2);
        assert!(show("nope").is_err());
    }
}
