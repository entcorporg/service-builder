//! The variables a step can read, for the forms: `input` and its fields, and what the steps before it bound.
//!
//! Mirrors what the web editor offered as suggestions. The validator stays authoritative: this only helps to type
//! the right path.

use std::collections::BTreeMap;

use sb_model::{Project, Step};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Var {
    pub path: String,
    pub ty: String,
}

#[derive(Clone)]
struct Ty {
    /// `{"kind": "string"}` or `{"kind": "message", "name": ...}`.
    ty: Value,
    repeated: bool,
    optional: bool,
}

fn scalar(kind: &str) -> Ty {
    Ty {
        ty: serde_json::json!({ "kind": kind }),
        repeated: false,
        optional: false,
    }
}

fn message(name: &str) -> Ty {
    Ty {
        ty: serde_json::json!({ "kind": "message", "name": name }),
        repeated: false,
        optional: false,
    }
}

fn type_label(t: &Ty) -> String {
    let base = match t.ty["kind"].as_str() {
        Some("message") => t.ty["name"].as_str().unwrap_or_default().to_string(),
        Some("map") => format!(
            "dictionnaire de {}",
            t.ty["value"]["kind"].as_str().unwrap_or("?")
        ),
        Some(k) => k.to_string(),
        None => "?".into(),
    };
    format!(
        "{}{}{base}",
        if t.repeated { "liste de " } else { "" },
        if t.optional { "optionnel " } else { "" }
    )
}

/// The scope after `step` ran: what it binds.
fn bind(project: &Project, scope: &mut BTreeMap<String, Ty>, step: &Step) {
    let v = serde_json::to_value(step).unwrap_or(Value::Null);
    let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let Some(kind) = text("type") else { return };
    if kind == "let" {
        if let Some(name) = text("name") {
            let repeated = v["repeated"].as_bool().unwrap_or(false);
            scope.insert(
                name.into(),
                Ty {
                    ty: v["valueType"].clone(),
                    repeated,
                    optional: v["optional"].as_bool().unwrap_or(false) && !repeated,
                },
            );
        }
        return;
    }
    // An outbound call binds its answer and, apart, its status.
    if kind == "httpCall" {
        if let (Some(var), Some(schema)) = (text("bind"), text("response")) {
            scope.insert(var.into(), message(schema));
        }
        if let Some(var) = text("statusBind") {
            scope.insert(var.into(), scalar("int32"));
        }
        return;
    }
    // The variant of a flag comes apart from the yes/no that `bind` holds.
    if kind == "flag"
        && let Some(var) = text("variantBind")
    {
        scope.insert(var.into(), scalar("string"));
    }
    // An API key's id comes apart from what `bind` holds (the key, or its owner).
    if matches!(kind, "apiKeyCreate" | "apiKeyVerify")
        && let Some(var) = text("keyIdBind")
    {
        scope.insert(var.into(), scalar("string"));
    }
    // The subject of a refresh token family comes apart from the new token that `bind` holds.
    if kind == "refreshRotate"
        && let Some(var) = text("subjectBind")
    {
        scope.insert(var.into(), scalar("string"));
    }
    // The cells a workbook refused come apart from the items that `bind` holds.
    if kind == "xlsxRead"
        && let (Some(var), Some(schema)) = (text("rejectedBind"), text("rejectedSchema"))
    {
        scope.insert(
            var.into(),
            Ty {
                repeated: true,
                ..message(schema)
            },
        );
    }
    // How many documents a search matches comes apart from the documents that `bind` holds.
    if kind == "searchQuery"
        && let Some(var) = text("totalBind")
    {
        scope.insert(var.into(), scalar("int64"));
    }
    // Whether the cache held the object (or the table the row) that `bind` receives.
    if matches!(kind, "cacheGet" | "sql")
        && let Some(var) = text("foundBind")
    {
        scope.insert(var.into(), scalar("bool"));
    }
    // The cursor of the next page of the audit journal: a number that may be absent.
    if kind == "auditRead"
        && let Some(var) = text("nextCursorBind")
    {
        scope.insert(
            var.into(),
            Ty {
                optional: true,
                ..scalar("int64")
            },
        );
    }
    let Some(var) = text("bind") else { return };
    let ty = match kind {
        "verifyPassword" | "flag" => scalar("bool"),
        // What is left of the quota after this request.
        "checkQuota" => scalar("int64"),
        // The number given, one after the other.
        "nextNumber" => scalar("int64"),
        // The score of the password, 0 to 4.
        "passwordStrength" => scalar("int32"),
        "hashPassword" | "randomToken" | "sha256" | "encrypt" | "decrypt" | "signJwt"
        | "apiKeyCreate" | "apiKeyVerify" | "refreshRotate" | "passkeyLoginFinish"
        | "imageSniff" | "objectPresignGet" | "objectPresignPut" => scalar("string"),
        // The file, in base64. (`pdfDocument` names a document, which is not a value: nothing reads it.)
        "pdfRender" => scalar("string"),
        "verifyJwt" | "cacheGet" => message(text("schema").unwrap_or_default()),
        // The documents found: a list of the schema of the index.
        "searchQuery" => {
            let index = text("index").unwrap_or_default();
            let Some(found) = project.services.iter().find_map(|s| s.search_index(index)) else {
                return;
            };
            Ty {
                repeated: true,
                ..message(&found.schema)
            }
        }
        // The items of the sheet: a list of the schema the step names.
        "xlsxRead" => Ty {
            repeated: true,
            ..message(text("schema").unwrap_or_default())
        },
        "totpGenerate" => message("TotpSetup"),
        "recoveryCodes" => Ty {
            repeated: true,
            ..scalar("string")
        },
        "passkeyRegisterStart" | "passkeyLoginStart" => message("PasskeyChallenge"),
        "objectGet" => Ty {
            optional: true,
            ..scalar("string")
        },
        "jwks" => message("Jwks"),
        // The entries of one page of the journal.
        "auditRead" => Ty {
            repeated: true,
            ..message("AuditEntry")
        },
        "sql" if text("op") == Some("count") => scalar("int64"),
        // Measures: a dictionary (a count or a sum of whole numbers is an int64), or the schema they are converted into.
        "sql" if text("op") == Some("aggregate") => {
            if v["dictionary"].as_bool().unwrap_or(false) {
                let whole = matches!(
                    v["measures"][0]["func"].as_str(),
                    Some("count") | Some("sum")
                );
                Ty {
                    ty: serde_json::json!({
                        "kind": "map",
                        "value": { "kind": if whole { "int64" } else { "double" } }
                    }),
                    repeated: false,
                    optional: false,
                }
            } else {
                let Some(schema) = text("into") else { return };
                Ty {
                    repeated: v["many"].as_bool().unwrap_or(false),
                    ..message(schema)
                }
            }
        }
        "sql" => {
            let has_columns = v["columns"].as_array().is_some_and(|c| !c.is_empty());
            if !has_columns {
                return;
            }
            // What a page adds: the number of rows that match, whether another page follows, the last row.
            if let Some(v) = text("totalBind") {
                scope.insert(v.into(), scalar("int64"));
            }
            if let Some(v) = text("moreBind") {
                scope.insert(v.into(), scalar("bool"));
            }
            if let (Some(v), Some(schema)) = (text("lastBind"), text("into")) {
                scope.insert(v.into(), message(schema));
            }
            let name = text("into").map_or_else(
                || {
                    sb_model::sql_row_name(
                        text("table").unwrap_or_default(),
                        text("id").unwrap_or_default(),
                    )
                },
                String::from,
            );
            Ty {
                repeated: v["many"].as_bool().unwrap_or(false),
                ..message(&name)
            }
        }
        "callRpc" => {
            let rpc = project
                .services
                .iter()
                .find(|s| Some(s.name.as_str()) == text("service"))
                .and_then(|s| {
                    s.rpcs
                        .iter()
                        .find(|r| Some(r.name.as_str()) == text("method"))
                });
            match rpc {
                Some(r) => message(&r.response),
                None => return,
            }
        }
        _ => return,
    };
    scope.insert(var.into(), ty);
}

/// Every readable value at a point: the variables, and the fields of the messages they hold (three levels deep).
///
/// `initial` is the message of `input` (none for a scheduled job), `before` the steps that ran before, outermost first.
pub fn variables(project: &Project, initial: Option<&str>, before: &[Step]) -> Vec<Var> {
    let mut scope: BTreeMap<String, Ty> = BTreeMap::new();
    if let Some(m) = initial.filter(|m| !m.is_empty()) {
        scope.insert("input".into(), message(m));
    }
    for step in before {
        bind(project, &mut scope, step);
    }
    // The rows that SQL steps give back are messages that are never stored.
    let with_rows = project.with_sql_rows();
    let mut out = vec![];
    fn walk(p: &Project, prefix: &str, t: &Ty, depth: usize, out: &mut Vec<Var>) {
        out.push(Var {
            path: prefix.into(),
            ty: type_label(t),
        });
        if depth >= 3 || t.repeated || t.ty["kind"] != "message" {
            return;
        }
        let Some(m) = t.ty["name"].as_str().and_then(|n| p.message(n)) else {
            return;
        };
        for f in &m.fields {
            let ty = Ty {
                ty: serde_json::to_value(&f.ty).unwrap_or(Value::Null),
                repeated: f.repeated,
                optional: f.optional && !f.repeated && !f.ty.is_message(),
            };
            walk(p, &format!("{prefix}.{}", f.name), &ty, depth + 1, out);
        }
    }
    // `input` first, then the others by name.
    let mut names: Vec<&String> = scope.keys().collect();
    names.sort_by_key(|n| (n.as_str() != "input", n.to_string()));
    for name in names {
        walk(&with_rows, name, &scope[name], 0, &mut out);
    }
    out
}

/// The variable a loop binds for its body, as a `let` the scope reads. Its type is the one of the list's elements,
/// found among the variables known before the loop (a list of schemas, of texts...).
pub fn loop_item(known: &[Var], item: &str, list: &sb_model::Expr) -> Step {
    let element = match list {
        sb_model::Expr::Path { path } => known
            .iter()
            .find(|v| v.path == *path)
            .and_then(|v| v.ty.strip_prefix("liste de "))
            .map(str::to_string),
        // `split` and the like give texts.
        _ => Some("string".to_string()),
    };
    let ty = match element.as_deref() {
        Some(n @ ("string" | "bool" | "int32" | "int64" | "float" | "double" | "uuid")) => {
            serde_json::from_value(serde_json::json!({ "kind": n }))
        }
        Some(n) => serde_json::from_value(serde_json::json!({ "kind": "message", "name": n })),
        None => serde_json::from_value(serde_json::json!({ "kind": "string" })),
    }
    .unwrap_or(sb_model::FieldType::String);
    Step::Let {
        id: String::new(),
        name: item.to_string(),
        value_type: ty,
        optional: false,
        repeated: false,
        mutable: false,
        value: sb_model::Expr::Raw {
            code: String::new(),
        },
        metric: None,
    }
}

/// `steps` with every `include` replaced by the steps of its fragment (of `service`, or shared), as they bind: what a
/// fragment binds at its top is visible after its include. An include that plays nothing is left out.
pub fn played(project: &Project, service: Option<&sb_model::Service>, steps: &[Step]) -> Vec<Step> {
    fn go(
        project: &Project,
        service: Option<&sb_model::Service>,
        steps: &[Step],
        depth: usize,
        out: &mut Vec<Step>,
    ) {
        for step in steps {
            match step {
                Step::Include { fragment, .. } => {
                    if depth < MAX_FRAGMENT_DEPTH
                        && let Some(f) = project.fragment(service, fragment)
                    {
                        go(project, service, &f.steps, depth + 1, out);
                    }
                }
                other => out.push(other.clone()),
            }
        }
    }
    let mut out = Vec::with_capacity(steps.len());
    go(project, service, steps, 0, &mut out);
    out
}

/// Fragments that include each other deeper than this are not followed (the validator refuses them anyway).
const MAX_FRAGMENT_DEPTH: usize = 8;

/// What a fragment can read from the handlers that play it. A fragment is played in place by its `include` steps, so its
/// steps read the variables of each handler at that point: `input` and its fields, and what ran before the include.
/// `service` is the one the fragment belongs to, `None` for a shared fragment of the project, played by any service.
///
/// * Included somewhere: what **every** place that includes it gives, with the same type. `input.token` is offered when
///   each route that plays the fragment has a text `token` in its request, whatever the schema of that request; `input`
///   itself only when they all share one schema.
/// * Included nowhere yet (it is being written): the `input` fields of the routes (of the service, or of every service
///   for a shared fragment), any of them: the route that will include it has to have the ones the fragment reads, which
///   the validator checks there.
pub fn fragment_ambient(
    project: &Project,
    service: Option<&sb_model::Service>,
    fragment: &str,
) -> Vec<Var> {
    let mut sites: Vec<Vec<Var>> = vec![];
    let services: Vec<&sb_model::Service> = match service {
        Some(s) => vec![s],
        // A service with a fragment of that name plays its own.
        None => project
            .services
            .iter()
            .filter(|s| !s.fragments.iter().any(|f| f.name == fragment))
            .collect(),
    };
    for svc in &services {
        let handlers = svc
            .rpcs
            .iter()
            .map(|r| (Some(r.request.clone()), &r.steps))
            .chain(
                svc.routes
                    .iter()
                    .map(|r| (Some(r.request.clone()), &r.steps)),
            )
            .chain(
                svc.consumers
                    .iter()
                    .map(|c| (project.topic(&c.topic).map(|t| t.message.clone()), &c.steps)),
            )
            .chain(svc.jobs.iter().map(|j| (None, &j.steps)));
        for (initial, steps) in handlers {
            include_sites(
                project,
                svc,
                fragment,
                initial.as_deref(),
                steps,
                &mut vec![],
                0,
                &mut sites,
            );
        }
    }
    let Some((first, others)) = sites.split_first() else {
        // Not played yet: what a route could give it.
        let mut seen = std::collections::BTreeSet::new();
        return services
            .iter()
            .flat_map(|s| &s.routes)
            .flat_map(|r| variables(project, Some(&r.request), &[]))
            .filter(|v| v.path != "input" && seen.insert(v.path.clone()))
            .collect();
    };
    first
        .iter()
        .filter(|v| others.iter().all(|site| site.contains(v)))
        .cloned()
        .collect()
}

/// Walks `steps` as they run and, at each `include` of `fragment`, records what can be read there. The steps of the
/// fragments met on the way are played too: what they bind stays visible after their include.
#[allow(clippy::too_many_arguments)]
fn include_sites(
    project: &Project,
    service: &sb_model::Service,
    fragment: &str,
    initial: Option<&str>,
    steps: &[Step],
    before: &mut Vec<Step>,
    depth: usize,
    sites: &mut Vec<Vec<Var>>,
) {
    for step in steps {
        match step {
            Step::Include { fragment: name, .. } => {
                if name == fragment {
                    sites.push(variables(project, initial, before));
                } else if depth < MAX_FRAGMENT_DEPTH
                    && let Some(played) = project.fragment(Some(service), name)
                {
                    include_sites(
                        project,
                        service,
                        fragment,
                        initial,
                        &played.steps,
                        before,
                        depth + 1,
                        sites,
                    );
                }
            }
            // A block has its own scope: what it binds is gone after it.
            Step::Branch {
                then, otherwise, ..
            } => {
                for side in [then, otherwise] {
                    let mut inner = before.clone();
                    include_sites(
                        project, service, fragment, initial, side, &mut inner, depth, sites,
                    );
                }
            }
            Step::ForEach {
                item,
                list,
                steps: body,
                ..
            } => {
                let mut inner = before.clone();
                let known = variables(project, initial, &inner);
                inner.push(loop_item(&known, item, list));
                include_sites(
                    project, service, fragment, initial, body, &mut inner, depth, sites,
                );
            }
            other => before.push(other.clone()),
        }
    }
}

/// The variables of a step of a fragment: what the handlers give it (`ambient`, see [`fragment_ambient`]), then what the
/// steps of the fragment before it bound, which hide a variable of the same name.
pub fn fragment_variables(project: &Project, ambient: &[Var], before: &[Step]) -> Vec<Var> {
    let own = variables(project, None, before);
    let root = |path: &str| path.split('.').next().unwrap_or_default().to_string();
    let rebound: std::collections::BTreeSet<String> = own.iter().map(|v| root(&v.path)).collect();
    ambient
        .iter()
        .filter(|v| !rebound.contains(&root(&v.path)))
        .cloned()
        .chain(own)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_model::sample;

    #[test]
    fn a_fragment_reads_what_every_handler_that_plays_it_gives() {
        let mut p = sample::showcase();
        let svc = &mut p.services[0];
        svc.fragments.push(sb_model::Fragment {
            name: "token_guard".into(),
            steps: vec![],
        });
        let paths = |p: &Project| -> Vec<String> {
            fragment_ambient(p, Some(&p.services[0]), "token_guard")
                .into_iter()
                .map(|v| v.path)
                .collect()
        };
        // Written before any route plays it: the fields a route could give, `input.token` among them.
        let free = paths(&p);
        assert!(free.contains(&"input.token".to_string()), "{free:?}");
        assert!(!free.contains(&"input".to_string()));
        // Played by `whoami` (WhoamiRequest) and `session` (SessionRequest): two schemas, one text `token` in each.
        let include = |id: &str| Step::Include {
            id: id.into(),
            fragment: "token_guard".into(),
        };
        for (name, id) in [("whoami", "i1"), ("session", "i2")] {
            let route = p.services[0]
                .routes
                .iter_mut()
                .find(|r| r.name == name)
                .unwrap();
            route.steps.insert(0, include(id));
        }
        assert_eq!(paths(&p), vec!["input.token".to_string()]);
        // One route alone: its whole request, by its schema.
        p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "session")
            .unwrap()
            .steps
            .remove(0);
        let one = fragment_ambient(&p, Some(&p.services[0]), "token_guard");
        assert!(
            one.contains(&Var {
                path: "input".into(),
                ty: "WhoamiRequest".into()
            }),
            "{one:?}"
        );
        // What ran before the include is given too, and a route without the field takes it away from all.
        let route = p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "whoami")
            .unwrap();
        route.steps.remove(0);
        let end = route.steps.len() - 1;
        route.steps.insert(end, include("i3"));
        assert!(paths(&p).contains(&"claims.sub".to_string()));
        let other = p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "place_order")
            .unwrap();
        other.steps.insert(0, include("i4"));
        let both = paths(&p);
        assert!(
            !both.contains(&"input.token".to_string()) && !both.contains(&"claims.sub".to_string()),
            "{both:?}"
        );
    }

    #[test]
    fn a_shared_fragment_reads_what_the_routes_of_every_service_that_plays_it_give() {
        let mut p = sample::showcase();
        p.fragments.push(sb_model::Fragment {
            name: "auth".into(),
            steps: vec![],
        });
        let paths = |p: &Project| -> Vec<String> {
            fragment_ambient(p, None, "auth")
                .into_iter()
                .map(|v| v.path)
                .collect()
        };
        // Played nowhere: the fields of the routes of every service.
        assert!(paths(&p).contains(&"input.token".to_string()));
        // Played by a route of the first service, through a fragment of that service.
        p.services[0].fragments.push(sb_model::Fragment {
            name: "guard".into(),
            steps: vec![Step::Include {
                id: "a".into(),
                fragment: "auth".into(),
            }],
        });
        let route = p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "whoami")
            .unwrap();
        route.steps.insert(
            0,
            Step::Include {
                id: "g".into(),
                fragment: "guard".into(),
            },
        );
        let given = paths(&p);
        assert!(given.contains(&"input.token".to_string()), "{given:?}");
        assert!(given.contains(&"input".to_string()), "{given:?}");
    }

    #[test]
    fn what_a_fragment_binds_is_read_after_its_include() {
        let mut p = sample::showcase();
        let route = p.services[0]
            .routes
            .iter()
            .find(|r| r.name == "whoami")
            .unwrap()
            .clone();
        let check = route
            .steps
            .iter()
            .find(|s| matches!(s, Step::VerifyJwt { .. }))
            .unwrap()
            .clone();
        p.fragments.push(sb_model::Fragment {
            name: "auth".into(),
            steps: vec![check],
        });
        let before = [Step::Include {
            id: "i".into(),
            fragment: "auth".into(),
        }];
        let direct = variables(&p, Some(&route.request), &before);
        assert!(!direct.iter().any(|v| v.path == "claims.sub"));
        let steps = played(&p, Some(&p.services[0]), &before);
        let vars = variables(&p, Some(&route.request), &steps);
        assert!(vars.iter().any(|v| v.path == "claims.sub"), "{vars:?}");
    }

    #[test]
    fn what_a_fragment_binds_comes_after_what_it_is_given_and_hides_the_same_name() {
        let p = sample::showcase();
        let ambient = vec![
            Var {
                path: "input.token".into(),
                ty: "string".into(),
            },
            Var {
                path: "claims".into(),
                ty: "Other".into(),
            },
            Var {
                path: "claims.old".into(),
                ty: "string".into(),
            },
        ];
        let verify: Step = serde_json::from_value(serde_json::json!({
            "type": "verifyJwt", "id": "v", "token": { "kind": "path", "path": "input.token" }, "bearer": true,
            "source": { "kind": "keys", "keyEnvs": ["JWT_SIGNING_KEY"] }, "issuer": "orders",
            "schema": "AccessClaims", "bind": "claims"
        }))
        .unwrap();
        let vars = fragment_variables(&p, &ambient, &[verify]);
        let paths: Vec<&str> = vars.iter().map(|v| v.path.as_str()).collect();
        assert_eq!(paths[0], "input.token");
        assert!(
            paths.contains(&"claims.sub") && !paths.contains(&"claims.old"),
            "{paths:?}"
        );
        assert_eq!(vars.iter().filter(|v| v.path == "claims").count(), 1);
    }

    #[test]
    fn input_and_its_fields_are_offered_then_what_a_step_bound() {
        let p = sample::orders();
        let svc = &p.services[0];
        let rpc = &svc.rpcs[0];
        let none = variables(&p, Some(&rpc.request), &[]);
        assert_eq!(none[0].path, "input");
        assert!(none.iter().any(|v| v.path.starts_with("input.")));
        assert!(!none.iter().any(|v| v.path == "order_id"));

        // The first step of CreateOrder is `let order_id`: it is there for the steps after it.
        let after = variables(&p, Some(&rpc.request), &rpc.steps[..1]);
        assert!(
            after
                .iter()
                .any(|v| v.path == "order_id" && v.ty == "string"),
            "{after:?}"
        );
    }

    #[test]
    fn a_rendered_pdf_is_a_text_and_the_document_itself_is_not_offered() {
        let mut p = sample::orders();
        sample::add_invoice_pdf(&mut p);
        let route = p.services[0]
            .routes
            .iter()
            .find(|r| r.name == "invoice_pdf")
            .unwrap();
        let vars = variables(&p, Some(&route.request), &route.steps);
        assert!(
            vars.iter().any(|v| v.path == "pdf" && v.ty == "string"),
            "{vars:?}"
        );
        assert!(!vars.iter().any(|v| v.path == "doc"), "{vars:?}");
    }

    #[test]
    fn what_is_left_of_a_quota_is_offered_to_the_steps_after_it() {
        let mut p = sample::orders();
        sample::add_jwt(&mut p);
        sample::add_usage(&mut p);
        let route = p.services[0]
            .routes
            .iter()
            .find(|r| r.name == "usage_report")
            .unwrap();
        let before = variables(&p, Some(&route.request), &route.steps[..1]);
        assert!(!before.iter().any(|v| v.path == "calls_left"));
        let after = variables(&p, Some(&route.request), &route.steps[..2]);
        let left = after.iter().find(|v| v.path == "calls_left").unwrap();
        assert_eq!(left.ty, "int64");
    }

    #[test]
    fn a_job_has_no_input() {
        let p = sample::orders();
        let vars = variables(&p, None, &[]);
        assert!(vars.is_empty());
    }

    #[test]
    fn the_rows_of_a_select_are_typed_by_their_columns() {
        let p = sample::showcase();
        // Every step of the showcase that selects rows binds a variable whose fields can then be read.
        let mut found = false;
        for svc in &p.services {
            for r in svc
                .rpcs
                .iter()
                .map(|r| &r.steps)
                .chain(svc.routes.iter().map(|r| &r.steps))
            {
                for (i, s) in r.iter().enumerate() {
                    if let Step::Sql {
                        bind: Some(b),
                        columns,
                        many: false,
                        ..
                    } = s
                        && !columns.is_empty()
                    {
                        let vars = variables(&p, None, &r[..=i]);
                        assert!(vars.iter().any(|v| v.path == *b), "{b}");
                        assert!(
                            vars.iter().any(|v| v.path.starts_with(&format!("{b}."))),
                            "{b}"
                        );
                        found = true;
                    }
                }
            }
        }
        assert!(found, "the showcase has a select that binds its row");
    }
}
