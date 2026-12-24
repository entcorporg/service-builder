//! Where a diagnostic is, said in words: its JSON pointer (`/services/0/routes/8/steps/5/fields/0/value`) read
//! against the project (`Service Auth › Route POST /totp › Étape 6 · Répondre › Champ secret › value`), and the place
//! of the window that shows it.

use sb_model::Project;
use serde_json::Value;

use crate::app::{App, Page};
use crate::pages::canvas::{Sel, select};

/// The place of the window where the faulty element is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Service(String),
    /// A route: its steps have a page of their own.
    Route(String, String),
    /// The GraphQL of a service: its configurator.
    Graphql(String),
    Topic(String),
    Domain(String),
    Message(String),
    Infra,
    /// The panel of the project (nothing selected on the canvas): its shared fragments.
    Project,
    Nowhere,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// From the outside in: `["Service Auth", "Route POST /totp", "Étape 6 · Répondre", "Champ secret", "value"]`.
    pub parts: Vec<String>,
    pub target: Target,
}

impl Place {
    pub fn text(&self) -> String {
        self.parts.join(" › ")
    }
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// The lists of steps inside a step, as the cards name them.
fn branch(key: &str) -> Option<&'static str> {
    Some(match key {
        "steps" => return None,
        "then" => "alors",
        "else" | "otherwise" => "sinon",
        "onError" => "en cas d’erreur",
        _ => return None,
    })
}

/// The element `index` of the list `key`, named.
fn element(key: &str, index: usize, el: &Value) -> Vec<String> {
    let name = text(el, "name");
    let named = |what: &str| match name {
        Some(n) => format!("{what} {n}"),
        None => format!("{what} n°{}", index + 1),
    };
    // A step, in the body of a flow or in a branch of another step.
    if let Some(kind) = text(el, "type").filter(|_| el.get("id").is_some() || key == "steps") {
        let step = format!(
            "Étape {} · {}",
            index + 1,
            crate::pages::stepcards::title(kind)
        );
        return match branch(key) {
            Some(side) => vec![side.to_string(), step],
            None if key == "steps" => vec![step],
            None => vec![key.to_string(), step],
        };
    }
    vec![match key {
        "services" => named("Service"),
        "topics" => named("Topic"),
        "domains" => named("Domaine"),
        "messages" => named("Schéma"),
        "rpcs" => named("RPC"),
        "routes" => match (text(el, "method"), text(el, "path")) {
            (Some(method), Some(path)) => format!("Route {} {path}", method.to_uppercase()),
            _ => named("Route"),
        },
        "consumers" => match text(el, "topic") {
            Some(topic) => format!("{} ← {topic}", named("Consumer")),
            None => named("Consumer"),
        },
        "jobs" => named("Tâche"),
        "fragments" => named("Fragment"),
        "tables" => named("Table"),
        "columns" => named("Colonne"),
        "indexes" => named("Index"),
        "templates" => match text(el, "eventType") {
            Some(event) => format!("Mail {event}"),
            None => named("Mail"),
        },
        "senders" => named("Expéditeur"),
        "graphqlSources" => named("Source GraphQL"),
        "graphqlRoots" => named("Racine GraphQL"),
        "fields" => match name.or_else(|| text(el, "field")) {
            Some(n) => format!("Champ {n}"),
            None => format!("Champ n°{}", index + 1),
        },
        _ => match name {
            Some(n) => format!("{key} {n}"),
            None => format!("{key} n°{}", index + 1),
        },
    }]
}

/// Reads the pointer of a diagnostic against the project.
pub fn place(project: &Project, pointer: &str) -> Place {
    let root = serde_json::to_value(project).unwrap_or(Value::Null);
    let segments: Vec<String> = pointer
        .split('/')
        .skip(1)
        .map(|s| s.replace("~1", "/").replace("~0", "~"))
        .collect();
    let mut parts = vec![];
    let mut target = Target::Nowhere;
    let mut at = &root;
    let mut i = 0;
    while i < segments.len() {
        let key = segments[i].as_str();
        // Settings left as they come are not written in the project: the page is known all the same.
        if i == 0 && matches!(key, "pods" | "openapi" | "outbox") {
            target = Target::Infra;
        }
        if i == 0 && matches!(key, "fragments" | "metrics" | "validation") {
            target = Target::Project;
        }
        if let (2, Target::Service(service)) = (i, &target)
            && key.starts_with("graphql")
        {
            target = Target::Graphql(service.clone());
        }
        let Some(child) = at.get(key).or_else(|| {
            let index: usize = key.parse().ok()?;
            at.get(index)
        }) else {
            // What the project does not hold (a field that is missing): said as it is.
            parts.extend(segments[i..].iter().cloned());
            break;
        };
        let index = segments.get(i + 1).and_then(|s| s.parse::<usize>().ok());
        match (
            child.as_array(),
            index.and_then(|n| Some((n, child.get(n)?))),
        ) {
            (Some(_), Some((n, el))) => {
                parts.extend(element(key, n, el));
                let name = text(el, "name").unwrap_or_default().to_string();
                match (i, key, &target) {
                    (0, "services", _) => target = Target::Service(name),
                    (0, "topics", _) => target = Target::Topic(name),
                    (0, "domains", _) => target = Target::Domain(name),
                    (0, "messages", _) => target = Target::Message(name),
                    (2, "routes", Target::Service(service)) => {
                        target = Target::Route(service.clone(), name);
                    }
                    _ => {}
                }
                at = el;
                i += 2;
            }
            _ => {
                parts.push(key.to_string());
                at = child;
                i += 1;
            }
        }
    }
    if parts.is_empty() {
        parts.push("Projet".into());
    }
    Place { parts, target }
}

/// Shows the place in the window.
pub fn go(app: &mut App, target: &Target) {
    match target {
        Target::Service(name) => {
            app.page = Page::Architecture;
            select(app, Some(Sel::Service(name.clone())));
        }
        Target::Route(service, route) => {
            select(app, Some(Sel::Service(service.clone())));
            crate::pages::endpoint::open(app, service, route);
        }
        Target::Graphql(service) => {
            select(app, Some(Sel::Service(service.clone())));
            crate::pages::graphql::open(app, service);
        }
        Target::Topic(name) => {
            app.page = Page::Architecture;
            select(app, Some(Sel::Topic(name.clone())));
        }
        Target::Domain(name) => {
            app.page = Page::Architecture;
            select(app, Some(Sel::Domain(name.clone())));
        }
        Target::Message(name) => {
            app.page = Page::Architecture;
            app.open.insert(format!("msg:{name}"));
            select(app, Some(Sel::Messages(name.clone())));
        }
        Target::Infra => app.page = Page::Infra,
        Target::Project => {
            app.page = Page::Architecture;
            select(app, None);
        }
        Target::Nowhere => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_is_said_in_words_and_leads_to_its_place() {
        let p = sb_model::sample::orders();
        let (si, svc) = p
            .services
            .iter()
            .enumerate()
            .find(|(_, s)| s.routes.iter().any(|r| !r.steps.is_empty()))
            .unwrap();
        let (ri, route) = svc
            .routes
            .iter()
            .enumerate()
            .find(|(_, r)| !r.steps.is_empty())
            .unwrap();
        let found = place(
            &p,
            &format!("/services/{si}/routes/{ri}/steps/0/fields/0/value"),
        );
        assert_eq!(
            found.target,
            Target::Route(svc.name.clone(), route.name.clone())
        );
        assert_eq!(found.parts[0], format!("Service {}", svc.name));
        assert!(found.parts[1].starts_with("Route ") && found.parts[1].ends_with(&route.path));
        assert!(
            found.parts[2].starts_with("Étape 1 · "),
            "{:?}",
            found.parts
        );
        // What the step does not hold is kept as the pointer says it.
        assert_eq!(found.parts.last().unwrap(), "value");

        let rpc = place(&p, "/services/0/rpcs/0/request");
        assert_eq!(rpc.target, Target::Service(p.services[0].name.clone()));
        assert_eq!(
            rpc.text(),
            format!(
                "Service {} › RPC {} › request",
                p.services[0].name, p.services[0].rpcs[0].name
            )
        );
        assert_eq!(
            place(&p, "/services/0/graphql").target,
            Target::Graphql(p.services[0].name.clone())
        );
        let topic = place(&p, "/topics/0/message");
        assert_eq!(topic.target, Target::Topic(p.topics[0].name.clone()));
        let message = place(&p, "/messages/0/fields/0");
        assert_eq!(message.target, Target::Message(p.messages[0].name.clone()));
        assert_eq!(
            message.parts,
            [
                format!("Schéma {}", p.messages[0].name),
                format!("Champ {}", p.messages[0].fields[0].name)
            ]
        );
        assert_eq!(place(&p, "/pods/traefik").target, Target::Infra);
        assert_eq!(place(&p, "").text(), "Projet");
        // An element that is gone: no panic, the rest as it is.
        assert_eq!(
            place(&p, "/services/99/port").parts,
            ["services", "99", "port"]
        );
    }
}
