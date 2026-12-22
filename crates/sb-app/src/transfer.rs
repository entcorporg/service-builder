//! Copies a service from one project to another: between two windows, each on its own project.
//!
//! A copy is the service whole (RPCs, routes, tables, consumers, jobs), the topics it produces or reads, and the
//! schemas all of these need. It is written to `copied.json` in the folder of the application, which every window
//! reads: copied in one, it is pasted in any other, as often as wanted.
//!
//! Pasting never changes what the project already has. What comes with the same name as something there is the same
//! thing when it is identical (a shared schema, a topic both projects have) and takes another name when it differs,
//! and the service is renamed and given free ports when its own are taken. A call to a service that was not copied
//! stays as it is: the project says so in its problems.

use std::collections::BTreeSet;
use std::fs;

use sb_model::{FieldType, Message, Position, Project, Service, Topic};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::rename;
use crate::store::Local;

/// A service out of its project, with what it needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Copied {
    /// The name of the project it comes from.
    pub from: String,
    pub service: Service,
    #[serde(default)]
    pub topics: Vec<Topic>,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// The shared fragments of the project its steps play.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fragments: Vec<sb_model::Fragment>,
}

/// What pasting did, for the window to tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pasted {
    /// The name the service has in the project.
    pub service: String,
    /// The topics and schemas added (the others were already there, identical).
    pub topics: usize,
    pub messages: usize,
    /// `(name it had, name it got)` of what differed from its namesake in the project.
    pub renamed: Vec<(String, String)>,
}

/// The schemas a kind of step needs without naming them: the project must have one of that very name (`E_TOTP_SCHEMA`
/// and the like), so it comes along with the step.
const IMPLIED: [(&str, &str); 5] = [
    ("jwks", "Jwks"),
    ("totpGenerate", "TotpSetup"),
    ("passkeyRegisterStart", "PasskeyChallenge"),
    ("passkeyLoginStart", "PasskeyChallenge"),
    ("auditRead", "AuditEntry"),
];

fn strings(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(s) => {
            out.insert(s.clone());
        }
        Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// The service with its topics and the schemas they need, or `None` when the project has no such service.
///
/// What the service refers to is read from its JSON: every text in it that is the name of a topic or of a schema
/// counts, so that a new kind of step is followed without a word here (at worst a schema too many comes along).
pub fn copy(project: &Project, service: &str) -> Option<Copied> {
    let svc = project.service(service)?.clone();
    let mut named = BTreeSet::new();
    strings(&serde_json::to_value(&svc).ok()?, &mut named);
    // The shared fragments it plays, and the ones those play: what they name comes along too.
    let mut fragments: Vec<sb_model::Fragment> = vec![];
    let mut played: Vec<String> = vec![];
    let includes = |steps: &[sb_model::Step], out: &mut Vec<String>| {
        for step in steps {
            step.walk(&mut |s| {
                if let sb_model::Step::Include { fragment, .. } = s {
                    out.push(fragment.clone());
                }
            });
        }
    };
    for step in svc.handler_steps() {
        includes(std::slice::from_ref(step), &mut played);
    }
    for f in &svc.fragments {
        includes(&f.steps, &mut played);
    }
    while let Some(name) = played.pop() {
        if svc.fragments.iter().any(|f| f.name == name) || fragments.iter().any(|f| f.name == name)
        {
            continue;
        }
        if let Some(f) = project.fragments.iter().find(|f| f.name == name) {
            includes(&f.steps, &mut played);
            fragments.push(f.clone());
        }
    }
    // In the order of the project.
    fragments.sort_by_key(|f| project.fragments.iter().position(|g| g.name == f.name));
    strings(&serde_json::to_value(&fragments).ok()?, &mut named);
    let topics: Vec<Topic> = project
        .topics
        .iter()
        .filter(|t| named.contains(&t.name) || t.producers.iter().any(|p| p == service))
        .map(|t| {
            let mut t = t.clone();
            // The other producers stay in their project.
            t.producers.retain(|p| p == service);
            t
        })
        .collect();
    // The schemas named, and the ones their fields are made of.
    let mut wanted: Vec<&str> = topics.iter().map(|t| t.message.as_str()).collect();
    wanted.extend(named.iter().map(String::as_str));
    // The type of a step is one of the texts of the service.
    wanted.extend(
        IMPLIED
            .iter()
            .filter(|(step, _)| named.contains(*step))
            .map(|(_, schema)| *schema),
    );
    let mut kept = BTreeSet::new();
    while let Some(name) = wanted.pop() {
        let Some(message) = project.message(name) else {
            continue;
        };
        if kept.insert(name) {
            for field in &message.fields {
                if let FieldType::Message { name } = &field.ty {
                    wanted.push(name);
                }
            }
        }
    }
    Some(Copied {
        from: project.name.clone(),
        service: svc,
        messages: project
            .messages
            .iter()
            .filter(|m| kept.contains(m.name.as_str()))
            .cloned()
            .collect(),
        topics,
        fragments,
    })
}

fn unique(base: &str, taken: &[&str]) -> String {
    if !taken.contains(&base) {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base}{i}"))
        .find(|n| !taken.contains(&n.as_str()))
        .unwrap_or_default()
}

/// The same topic, wherever it is drawn and whoever produces it.
fn same_topic(a: &Topic, b: &Topic) -> bool {
    (&a.message, a.partitions, a.replication_factor, &a.key_field)
        == (&b.message, b.partitions, b.replication_factor, &b.key_field)
}

/// A port of `base` and up that no service of the project uses.
fn free_port(taken: &BTreeSet<u16>, wanted: u16, base: u16) -> u16 {
    if !taken.contains(&wanted) {
        return wanted;
    }
    taken.iter().copied().max().unwrap_or(0).max(base) + 1
}

/// Adds the copied service to the project, with the topics and schemas it does not have yet.
pub fn paste(project: &mut Project, copied: &Copied) -> Pasted {
    // The copy as a project of its own: renaming there follows every reference (steps, consumers, producers).
    let mut part = Project {
        messages: copied.messages.clone(),
        topics: copied.topics.clone(),
        services: vec![copied.service.clone()],
        fragments: copied.fragments.clone(),
        ..Project::new("")
    };
    let mut renamed = vec![];

    // A schema that differs from its namesake takes another name; one renamed may make another differ in turn.
    loop {
        let clash = part.messages.iter().find_map(|m| {
            let there = project.message(&m.name)?;
            (there != m).then(|| m.name.clone())
        });
        let Some(name) = clash else {
            break;
        };
        let taken: Vec<&str> = project
            .messages
            .iter()
            .chain(&part.messages)
            .map(|m| m.name.as_str())
            .collect();
        let new = unique(&name, &taken);
        rename::message(&mut part, &name, &new);
        renamed.push((name, new));
    }
    part.messages.retain(|m| project.message(&m.name).is_none());

    let clashes: Vec<String> = part
        .topics
        .iter()
        .filter(|t| {
            project
                .topic(&t.name)
                .is_some_and(|there| !same_topic(there, t))
        })
        .map(|t| t.name.clone())
        .collect();
    for name in clashes {
        let taken: Vec<&str> = project
            .topics
            .iter()
            .chain(&part.topics)
            .map(|t| t.name.as_str())
            .collect();
        let new = unique(&name, &taken);
        rename::topic(&mut part, &name, &new);
        renamed.push((name, new));
    }

    let taken: Vec<&str> = project.services.iter().map(|s| s.name.as_str()).collect();
    let name = unique(&copied.service.name, &taken);
    if name != copied.service.name {
        rename::service(&mut part, &copied.service.name, &name);
    }

    // A shared fragment the project has, identical, is the one the service plays; one that differs from its namesake,
    // or has the name of a fragment of a service, takes another name. A fragment of the service itself gives way to a
    // shared one of the project.
    let names_of = |project: &Project, part: &Project| -> Vec<String> {
        project
            .fragments
            .iter()
            .chain(project.services.iter().flat_map(|s| &s.fragments))
            .chain(&part.fragments)
            .chain(part.services.iter().flat_map(|s| &s.fragments))
            .map(|f| f.name.clone())
            .collect()
    };
    for i in 0..part.fragments.len() {
        let name = part.fragments[i].name.clone();
        let same = project.fragments.iter().any(|f| *f == part.fragments[i]);
        let taken_there = project
            .fragments
            .iter()
            .chain(project.services.iter().flat_map(|s| &s.fragments))
            .any(|f| f.name == name);
        if !same && taken_there {
            let taken = names_of(project, &part);
            let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
            let new = unique(&name, &refs);
            part.rename_shared_fragment(i, &new);
            renamed.push((name, new));
        }
    }
    for i in 0..part.services[0].fragments.len() {
        let name = part.services[0].fragments[i].name.clone();
        if project.fragments.iter().any(|f| f.name == name) {
            let taken = names_of(project, &part);
            let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
            let new = unique(&name, &refs);
            part.services[0].rename_includes(&name, &new);
            part.services[0].fragments[i].name = new.clone();
            renamed.push((name, new));
        }
    }
    part.fragments.retain(|f| !project.fragments.contains(f));

    // A topic the project has: the service produces it there too, if it did.
    let (shared, new_topics): (Vec<Topic>, Vec<Topic>) = std::mem::take(&mut part.topics)
        .into_iter()
        .partition(|t| project.topic(&t.name).is_some());
    for topic in shared {
        if let Some(there) = project.topics.iter_mut().find(|t| t.name == topic.name) {
            for producer in topic.producers {
                if !there.producers.contains(&producer) {
                    there.producers.push(producer);
                }
            }
        }
    }

    let mut svc = part.services.remove(0);
    let ports: BTreeSet<u16> = project
        .services
        .iter()
        .flat_map(|s| [Some(s.port), s.http_port])
        .flatten()
        .collect();
    svc.port = free_port(&ports, svc.port, 50050);
    if let Some(http) = svc.http_port {
        let mut ports = ports.clone();
        ports.insert(svc.port);
        svc.http_port = Some(free_port(&ports, http, 8080));
    }

    // On the canvas: under what the project has, the new topics keeping their place around the service. In an empty
    // project, where it was.
    let drawn: Vec<Position> = project
        .services
        .iter()
        .map(|s| s.position)
        .chain(project.topics.iter().map(|t| t.position))
        .collect();
    let at = if drawn.is_empty() {
        svc.position
    } else {
        Position {
            x: drawn.iter().map(|p| p.x).fold(f64::INFINITY, f64::min),
            y: drawn.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max) + 220.0,
        }
    };
    let (dx, dy) = (at.x - svc.position.x, at.y - svc.position.y);
    svc.position = at;
    let pasted = Pasted {
        service: svc.name.clone(),
        topics: new_topics.len(),
        messages: part.messages.len(),
        renamed,
    };
    project.topics.extend(new_topics.into_iter().map(|mut t| {
        t.position.x += dx;
        t.position.y += dy;
        t
    }));
    project.messages.append(&mut part.messages);
    project.fragments.append(&mut part.fragments);
    project.services.push(svc);
    pasted
}

// ---- between the windows ----

fn file(local: &Local) -> std::path::PathBuf {
    local.data.join("copied.json")
}

/// Makes the copy the one every window can paste.
pub fn put(local: &Local, copied: &Copied) -> Result<(), String> {
    let text = serde_json::to_string_pretty(copied).map_err(|e| e.to_string())?;
    crate::store::write_private(&file(local), &(text + "\n"))
}

/// The copy there is to paste.
pub fn get(local: &Local) -> Option<Copied> {
    serde_json::from_str(&fs::read_to_string(file(local)).ok()?).ok()
}

/// When the copy was made (milliseconds; 0 when there is none): a window reads it again when this changes.
pub fn stamp(local: &Local) -> u64 {
    fs::metadata(file(local))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// Nothing is left to paste.
pub fn forget(local: &Local) {
    let _ = fs::remove_file(file(local));
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_model::has_errors;

    fn errors(p: &Project) -> Vec<String> {
        sb_codegen::diagnose(p)
            .into_iter()
            .filter(|d| d.severity == sb_model::Severity::Error)
            .map(|d| format!("{} {}: {}", d.code, d.path, d.message))
            .collect()
    }

    /// The services of the example that call no other service: copied alone, they are a project that stands.
    fn standalone(p: &Project) -> Vec<String> {
        p.services
            .iter()
            .filter(|s| {
                let mut alone = Project::new("Alone");
                paste(&mut alone, &copy(p, &s.name).unwrap());
                !has_errors(&sb_codegen::diagnose(&alone))
            })
            .map(|s| s.name.clone())
            .collect()
    }

    #[test]
    fn a_copied_service_takes_the_shared_fragments_it_plays() {
        use sb_model::{Fragment, LogLevel, Step};
        let log = |id: &str| Step::Log {
            id: id.into(),
            level: LogLevel::Info,
            message: id.into(),
            metric: None,
        };
        let include = |id: &str, fragment: &str| Step::Include {
            id: id.into(),
            fragment: fragment.into(),
        };
        let mut from = sb_model::sample::orders();
        from.fragments = vec![
            Fragment {
                name: "auth".into(),
                steps: vec![log("a"), include("r", "roles")],
            },
            Fragment {
                name: "roles".into(),
                steps: vec![log("b")],
            },
            Fragment {
                name: "unused".into(),
                steps: vec![log("c")],
            },
        ];
        let name = from.services[0].name.clone();
        from.services[0].routes[0]
            .steps
            .insert(0, include("i", "auth"));
        let copied = copy(&from, &name).unwrap();
        let names: Vec<&str> = copied.fragments.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["auth", "roles"]);

        // Into a project that has `roles` identical, `auth` different, and a service with a fragment named `auth2`.
        let mut to = sb_model::sample::orders();
        to.fragments = vec![
            Fragment {
                name: "roles".into(),
                steps: vec![log("b")],
            },
            Fragment {
                name: "auth".into(),
                steps: vec![log("other")],
            },
        ];
        to.services[1].fragments = vec![Fragment {
            name: "auth2".into(),
            steps: vec![log("z")],
        }];
        let pasted = paste(&mut to, &copied);
        let names: Vec<&str> = to.fragments.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["roles", "auth", "auth3"]);
        assert!(
            pasted
                .renamed
                .contains(&("auth".to_string(), "auth3".to_string()))
        );
        let svc = to.service(&pasted.service).unwrap();
        assert!(
            matches!(&svc.routes[0].steps[0], Step::Include { fragment, .. } if fragment == "auth3")
        );
        let errors: Vec<_> = sb_model::validate(&to)
            .into_iter()
            .filter(|d| d.code.contains("FRAGMENT"))
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn a_service_is_pasted_into_another_project_with_its_topics_and_schemas() {
        let source = sb_model::sample::orders();
        assert!(errors(&source).is_empty(), "{:?}", errors(&source));
        let names = standalone(&source);
        assert!(!names.is_empty(), "no service of the example stands alone");
        let name = &names[0];
        let copied = copy(&source, name).unwrap();
        assert_eq!(copied.from, source.name);
        let svc = source.service(name).unwrap();
        // Its consumers' topics come along, and only it produces them here.
        for c in &svc.consumers {
            assert!(
                copied.topics.iter().any(|t| t.name == c.topic),
                "{}",
                c.topic
            );
        }
        for t in &copied.topics {
            assert!(t.producers.iter().all(|p| p == name));
            assert!(copied.messages.iter().any(|m| m.name == t.message));
        }
        for r in &svc.rpcs {
            assert!(copied.messages.iter().any(|m| m.name == r.request));
            assert!(copied.messages.iter().any(|m| m.name == r.response));
        }

        let mut other = Project::new("Other");
        let pasted = paste(&mut other, &copied);
        assert_eq!(pasted.service, *name);
        assert_eq!(pasted.topics, copied.topics.len());
        assert_eq!(pasted.messages, copied.messages.len());
        assert!(pasted.renamed.is_empty());
        assert!(errors(&other).is_empty(), "{:?}", errors(&other));

        // Again: the service gets another name and free ports, the topics and schemas are the ones already there.
        let again = paste(&mut other, &copied);
        assert_eq!(again.service, format!("{name}2"));
        assert_eq!((again.topics, again.messages), (0, 0));
        assert_eq!(other.topics.len(), copied.topics.len());
        assert_eq!(other.messages.len(), copied.messages.len());
        let (a, b) = (&other.services[0], &other.services[1]);
        assert_ne!(a.port, b.port);
        assert!(a.http_port.is_none() || a.http_port != b.http_port);
        assert_ne!((a.position.x, a.position.y), (b.position.x, b.position.y));
        // It produces what the first one produced.
        for t in &copied.topics {
            if t.producers.contains(name) {
                assert!(
                    other
                        .topic(&t.name)
                        .unwrap()
                        .producers
                        .contains(&again.service)
                );
            }
        }
    }

    /// Every service of the complete example, pasted alone: no schema it needs is left behind, the ones a step
    /// needs by its kind (`TotpSetup`, `Jwks`…) included.
    #[test]
    fn no_schema_a_service_needs_is_left_behind() {
        let source = sb_model::sample::showcase();
        assert!(errors(&source).is_empty(), "{:?}", errors(&source));
        let mut implied = 0;
        for svc in &source.services {
            let copied = copy(&source, &svc.name).unwrap();
            implied += IMPLIED
                .iter()
                .filter(|(_, schema)| copied.messages.iter().any(|m| m.name == *schema))
                .count();
            let mut alone = Project::new("Alone");
            paste(&mut alone, &copied);
            let missing: Vec<String> = errors(&alone)
                .into_iter()
                .filter(|e| e.contains("unknown message") || e.contains("_SCHEMA"))
                .collect();
            assert!(missing.is_empty(), "{}: {missing:?}", svc.name);
        }
        assert!(
            implied > 0,
            "the example has no step that needs a schema by its kind"
        );
    }

    #[test]
    fn what_differs_from_its_namesake_takes_another_name() {
        let source = sb_model::sample::orders();
        let name = standalone(&source).remove(0);
        let copied = copy(&source, &name).unwrap();
        // The project has a schema and a topic of the same names, but not the same.
        let mut other = Project::new("Other");
        let mut message = copied.messages[0].clone();
        message.fields.clear();
        other.messages.push(message.clone());
        let topic = copied.topics.first().cloned().map(|mut t| {
            t.partitions += 1;
            t
        });
        other.topics.extend(topic.clone());

        let pasted = paste(&mut other, &copied);
        // Its own are kept as they were, and the service uses the renamed ones.
        assert_eq!(other.message(&message.name), Some(&message));
        assert!(
            pasted
                .renamed
                .contains(&(message.name.clone(), format!("{}2", message.name)))
        );
        assert_eq!(
            other.message(&format!("{}2", message.name)).unwrap().fields,
            copied.messages[0].fields
        );
        if let Some(topic) = topic {
            assert_eq!(
                other.topic(&topic.name).unwrap().partitions,
                topic.partitions
            );
            assert!(other.topic(&format!("{}2", topic.name)).is_some());
        }
        // Only the schema of the project's own topic may now be unused or mismatched: the pasted part stands.
        let text = serde_json::to_string(other.service(&pasted.service).unwrap()).unwrap();
        assert!(text.contains(&format!("{}2", message.name)) || !text.contains(&message.name));
    }

    #[test]
    fn a_copy_goes_from_one_window_to_the_others() {
        let dir = std::env::temp_dir().join(format!("sb-transfer-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let local = Local { data: dir.clone() };
        assert!(get(&local).is_none());
        assert_eq!(stamp(&local), 0);
        let source = sb_model::sample::orders();
        let copied = copy(&source, &source.services[0].name).unwrap();
        put(&local, &copied).unwrap();
        assert_eq!(get(&local), Some(copied));
        assert_ne!(stamp(&local), 0);
        forget(&local);
        assert!(get(&local).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
