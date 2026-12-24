//! The showcase with `sample::add_shared_keys`: heavy steps that take a place before they run, a route that is for the other
//! services only, and the keys of the tokens published on a topic and read from it.

use std::path::Path;

use crate::{GeneratedFile, generate};
use sb_model::{Project, sample};

fn project() -> Project {
    let mut p = sample::showcase();
    sample::add_shared_keys(&mut p);
    p
}

/// The sample, plus an internal route on the path of a public one (another method).
fn with_a_shared_path() -> Project {
    let mut p = project();
    let routes = &mut p.services[0].routes;
    let mut sync = routes.iter().find(|r| r.name == "whoami").unwrap().clone();
    sync.name = "whoami_sync".into();
    sync.method = sb_model::HttpMethod::Delete;
    sync.internal = true;
    routes.push(sync);
    with_metrics(&mut p);
    p
}

fn files() -> Vec<GeneratedFile> {
    generate(&project()).unwrap()
}

fn text<'a>(files: &'a [GeneratedFile], path: &str) -> &'a str {
    &files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("missing {path}"))
        .content
}

/// Keeps the export under `target/export-shared-keys`, to build it and run the tests of its runtime:
/// `cargo test -p sb-codegen -- --ignored keeps_a_shared_keys_export`, then `cargo test -p eda-runtime` there.
#[test]
#[ignore]
fn keeps_a_shared_keys_export() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/export-shared-keys");
    // The build directory is kept: only the sources are written again.
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if entry.file_name() != "target" && entry.file_name() != "Cargo.lock" {
            let path = entry.path();
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
    }
    crate::write_to_dir(&generate(&with_a_shared_path()).unwrap(), &dir).unwrap();
}

const ORDERS: &str = "services/orders/src";
const PAYMENTS: &str = "services/payments/src";

#[test]
fn a_heavy_step_takes_a_place_before_it_runs_and_steps_of_a_group_share_them() {
    let files = files();
    let login = text(&files, &format!("{ORDERS}/flows/api/login.rs"));
    assert!(
        login.contains("let password_ok: bool = { let _slot = eda_runtime::limit::enter(\"argon2\", 4).await?; eda_runtime::crypto::verify_password(input.password.clone(), stored.clone()).await };"),
        "{login}"
    );
    let signup = text(&files, &format!("{ORDERS}/flows/api/signup.rs"));
    // The same group as the login: four hashes at a time between them.
    assert!(
        signup.contains("let password_hash: String = { let _slot = eda_runtime::limit::enter(\"argon2\", 4).await?; eda_runtime::crypto::hash_password(input.password.clone()).await? };"),
        "{signup}"
    );
    // Without a group, the places are the step's own: they are named after it.
    assert!(signup.contains("{ let _slot = eda_runtime::limit::enter(\"s0\", 8).await?; eda_runtime::password::check_field(\"password\", "), "{signup}");
    let avatar = text(&files, &format!("{ORDERS}/flows/api/get_avatar.rs"));
    assert!(avatar.contains("let avatar: Option<String> = { let _slot = eda_runtime::limit::enter(\"objects\", 6).await?; eda_runtime::s3::get("), "{avatar}");
    let put = text(&files, &format!("{ORDERS}/flows/api/put_avatar.rs"));
    assert!(
        put.contains(
            "{ let _slot = eda_runtime::limit::enter(\"objects\", 6).await?; eda_runtime::s3::put("
        ),
        "{put}"
    );
    // A document holds its place for as long as it lives: from its start to the end of the flow.
    let pdf = text(
        &files,
        &format!("{ORDERS}/flows/api/invoices/invoice_pdf.rs"),
    );
    let slot = pdf
        .find("_slot = eda_runtime::limit::enter(\"pd1\", 2).await?;")
        .expect("a place for the document");
    assert!(
        slot < pdf.find("eda_runtime::pdf::Document::new(").unwrap(),
        "{pdf}"
    );
    // The module is part of the runtime, and its wait is documented with the rest of the environment.
    assert!(
        text(&files, "runtime/src/limit.rs")
            .contains("pub async fn enter(group: &str, size: u32) -> Result<Slot>")
    );
    assert!(text(&files, "runtime/src/lib.rs").contains("pub mod limit;"));
    assert!(text(&files, "README.md").contains("LIMIT_WAIT_MS"));
}

#[test]
fn a_step_without_a_limit_is_generated_as_before() {
    let files = generate(&sample::showcase()).unwrap();
    for f in files.iter().filter(|f| f.path.starts_with("services/")) {
        assert!(!f.content.contains("limit::enter"), "{}", f.path);
        assert!(!f.content.contains("internal_only"), "{}", f.path);
        assert!(!f.path.ends_with("transport/jwks.rs"), "{}", f.path);
    }
    let login = text(&files, &format!("{ORDERS}/flows/api/login.rs"));
    assert!(login.contains("let password_ok: bool = eda_runtime::crypto::verify_password(input.password.clone(), stored.clone()).await;"));
}

#[test]
fn an_internal_route_is_refused_through_a_proxy_and_told_to_nobody_outside() {
    let files = files();
    let http = text(&files, &format!("{ORDERS}/transport/http/mod.rs"));
    assert!(
        http.contains(".route(\"/.well-known/jwks.json\", get(well_known::jwks::handle_jwks).layer(axum::middleware::from_fn(internal_only)))"),
        "{http}"
    );
    assert!(http.contains("async fn internal_only(request: axum::extract::Request, next: axum::middleware::Next) -> Response"));
    assert!(
        http.contains("[\"forwarded\", \"x-forwarded-for\", \"x-forwarded-host\"]")
            && http.contains("return StatusCode::NOT_FOUND.into_response();")
    );
    // The other routes are served as they were.
    assert!(
        http.contains(".route(\"/whoami\", get(whoami::handle_whoami))"),
        "{http}"
    );
    // Neither the document of the API nor the README of the stack for the front tells the outside it exists.
    let openapi = text(&files, "services/orders/openapi.json");
    assert!(!openapi.contains("jwks.json") && openapi.contains("\"/whoami\""));
    assert!(text(&files, "README.md").contains("`GET /.well-known/jwks.json` -> `jwks` (JwksRequest, Jwks), internal: for the other services only"));
    // A service with no internal route has no such guard.
    assert!(!text(&files, &format!("{PAYMENTS}/transport/http/mod.rs")).contains("internal_only"));
}

#[test]
fn a_path_shared_by_a_public_and_an_internal_route_guards_the_internal_one_only() {
    let p = with_a_shared_path();
    assert!(
        !sb_model::has_errors(&sb_model::validate(&p)),
        "{:?}",
        sb_model::validate(&p)
    );
    let files = generate(&p).unwrap();
    let http = text(&files, &format!("{ORDERS}/transport/http/mod.rs"));
    assert!(
        http.contains(".route(\"/whoami\", get(whoami::handle_whoami).merge(delete(whoami_sync::handle_whoami_sync).layer(axum::middleware::from_fn(internal_only))))"),
        "{http}"
    );
    assert!(http.contains("routing::{delete, get,"), "{http}");
    let openapi: serde_json::Value =
        serde_json::from_str(text(&files, "services/orders/openapi.json")).unwrap();
    assert!(
        openapi["paths"]["/whoami"]["get"].is_object()
            && openapi["paths"]["/whoami"]["delete"].is_null()
    );
}

#[test]
fn the_proxy_sends_nothing_to_an_internal_route() {
    let mut p = project();
    p.pods.traefik.enabled = true;
    // One more internal route, under a prefix the proxy sends whole to the service, with a parameter.
    let routes = &mut p.services[0].routes;
    let mut sync = routes
        .iter()
        .find(|r| r.path.starts_with("/orders/{"))
        .expect("a route by id")
        .clone();
    sync.name = "order_sync".into();
    sync.path = "/orders/{order_id}/sync.v2".into();
    sync.method = sb_model::HttpMethod::Get;
    sync.internal = true;
    routes.push(sync);
    let files = crate::pods::files(&p);
    let routers = text(&files, "traefik/dynamic/routers.yaml");
    // The JWKS was the only `/.well-known` path of the service: nothing is left to route there.
    assert!(!routers.contains("jwks.json"), "{routers}");
    // What a prefix would have covered is taken out of its rule, by method and path, a parameter being one segment.
    assert!(
        routers.contains("&& !(PathRegexp(`^/orders/[^/]+/sync\\\\.v2$`) && Method(`GET`))"),
        "{routers}"
    );
    // Without the internal routes the rules are the ones of before.
    let mut public = project();
    public.pods.traefik.enabled = true;
    for route in &mut public.services[0].routes {
        route.internal = false;
    }
    let routers = text(&crate::pods::files(&public), "traefik/dynamic/routers.yaml").to_string();
    assert!(
        routers.contains("Path(`/.well-known/jwks.json`)") && !routers.contains("&& !"),
        "{routers}"
    );
}

#[test]
fn an_internal_route_is_not_a_graphql_mutation() {
    let mut p = sample::showcase();
    let orders = &mut p.services[0];
    orders.graphql = true;
    let sdl =
        |p: &Project| text(&generate(p).unwrap(), "contracts/graphql/orders.graphql").to_string();
    let before = sdl(&p);
    let name = p.services[0]
        .routes
        .iter()
        .find(|r| {
            r.method == sb_model::HttpMethod::Post && r.body_format == sb_model::BodyFormat::Json
        })
        .map(|r| r.name.clone())
        .unwrap();
    let mutation = format!("  {}(input: JSON): JSON", {
        let mut parts = name.split('_');
        let first = parts.next().unwrap_or_default().to_string();
        first
            + &parts
                .map(|w| w[..1].to_uppercase() + &w[1..])
                .collect::<String>()
    });
    assert!(before.contains(&mutation), "{before}");
    p.services[0]
        .routes
        .iter_mut()
        .find(|r| r.name == name)
        .unwrap()
        .internal = true;
    assert!(!sdl(&p).contains(&mutation));
}

#[test]
fn the_service_that_signs_publishes_its_keys_and_the_one_that_verifies_follows_the_topic() {
    let files = files();
    let publisher = text(&files, &format!("{ORDERS}/transport/jwks.rs"));
    for part in [
        "let keys = pb::PublishedJwks {",
        "keys: eda_runtime::jwt::public_keys(&[\"JWT_SIGNING_KEY\"])?",
        ".map(|k| pb::PublishedJwk { kty: k.kty, crv: k.crv, alg: k.alg, kid: k.kid, x: k.x, ..Default::default() })",
        "tokio::spawn(eda_runtime::jwt::topic::publish(config.brokers.clone(), topics::ORDERS_JWKS, \"Orders\", keys));",
    ] {
        assert!(publisher.contains(part), "{part}\n{publisher}");
    }
    assert!(!publisher.contains("topic::follow"));
    let reader = text(&files, &format!("{PAYMENTS}/transport/jwks.rs"));
    for part in [
        "tokio::spawn(eda_runtime::jwt::topic::follow(config.brokers.clone(), topics::ORDERS_JWKS, |event: pb::PublishedJwks| {",
        ".map(|k| eda_runtime::jwt::Jwk { kty: k.kty, crv: k.crv, alg: k.alg, kid: k.kid, x: k.x })",
    ] {
        assert!(reader.contains(part), "{part}\n{reader}");
    }
    assert!(!reader.contains("topic::publish"));
    // Both start it, both declare the module, both make sure the topic exists.
    for service in [ORDERS, PAYMENTS] {
        assert!(
            text(&files, &format!("{service}/main.rs"))
                .contains("transport::jwks::spawn(&config)?;")
        );
        assert!(text(&files, &format!("{service}/transport/mod.rs")).contains("pub mod jwks;"));
        assert!(
            text(&files, &format!("{service}/app/bootstrap.rs"))
                .contains("name: topics::ORDERS_JWKS.to_string(), partitions: 1,")
        );
    }
    // The step checks the token with what was read, and asks the environment for nothing.
    let flow = text(&files, &format!("{PAYMENTS}/flows/api/payments/payer.rs"));
    assert!(
        flow.contains("eda_runtime::jwt::verify(eda_runtime::jwt::Source::Topic(contracts::topics::ORDERS_JWKS), \"orders\", token).await?"),
        "{flow}"
    );
    let config = text(&files, &format!("{PAYMENTS}/app/config.rs"));
    assert!(
        !config.contains("jwks_url") && !config.contains("JwtKeys::from_env"),
        "{config}"
    );
    // The seeds a service publishes the keys of are checked when it starts, even if no step of it names them.
    let mut p = project();
    p.services[0]
        .jwks_publish
        .as_mut()
        .unwrap()
        .key_envs
        .insert(0, "JWT_NEXT_KEY".into());
    let files = generate(&p).unwrap();
    assert!(
        text(&files, &format!("{ORDERS}/app/config.rs"))
            .contains("eda_runtime::jwt::JwtKeys::from_env(\"JWT_NEXT_KEY\")?;")
    );
    assert!(
        text(&files, &format!("{ORDERS}/transport/jwks.rs"))
            .contains("public_keys(&[\"JWT_NEXT_KEY\", \"JWT_SIGNING_KEY\"])?")
    );
}

#[test]
fn the_topic_of_the_keys_is_described_with_who_publishes_and_who_reads() {
    let files = files();
    let asyncapi = text(&files, "asyncapi.yaml");
    for part in [
        "Orders publishes `orders.jwks`",
        "The public keys of the tokens Orders signs (a JWKS), keyed by the name of the service",
        "Payments reads its keys from `orders.jwks`",
        "without a consumer group",
    ] {
        assert!(asyncapi.contains(part), "{part}");
    }
    let readme = text(&files, "README.md");
    assert!(readme.contains("publishes the public keys of its tokens (a JWKS) on `orders.jwks`"));
    assert!(readme.contains("reads the keys that check its tokens from `orders.jwks`"));
    // The event is a protobuf message like any other.
    let proto = files.iter().find(|f| f.path.ends_with(".proto")).unwrap();
    assert!(
        proto.content.contains("message PublishedJwks")
            && proto.content.contains("repeated PublishedJwk keys"),
        "{}",
        proto.content
    );
}

/// The token check written once for the project: the route of Payments plays it through an `include`, and so does a new
/// route of the first service, with another request schema that has a `token` too.
#[test]
fn a_shared_fragment_that_checks_the_token_is_played_by_the_services_that_include_it() {
    use sb_model::{Fragment, Step};
    let mut p = project();
    let route = p.services[1]
        .routes
        .iter_mut()
        .find(|r| r.path == "/payments/me")
        .unwrap();
    let check = route.steps.remove(0);
    assert!(matches!(check, Step::VerifyJwt { .. }));
    let include = |id: &str| Step::Include {
        id: id.into(),
        fragment: "auth".into(),
    };
    route.steps.insert(0, include("auth_me"));
    let me = route.clone();
    p.fragments = vec![Fragment {
        name: "auth".into(),
        steps: vec![check],
    }];
    // Another service, another request: the fragment reads its `token` all the same.
    let mut mine = me.clone();
    mine.name = "my_payments".into();
    mine.path = "/orders/payer".into();
    mine.request = "WhoamiRequest".into();
    mine.steps[0] = include("auth_payer");
    p.services[0].routes.push(mine);

    let errors: Vec<_> = sb_model::validate(&p)
        .into_iter()
        .filter(|d| d.severity == sb_model::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let files = generate(&p).unwrap();
    for (src, service) in [(PAYMENTS, &p.services[1]), (ORDERS, &p.services[0])] {
        let all: String = files
            .iter()
            .filter(|f| f.path.starts_with(src))
            .map(|f| f.content.as_str())
            .collect();
        assert!(all.contains("Source::Topic("), "{}", service.name);
        // Both follow the topic of the keys: the first service now reads the keys it publishes.
        assert!(text(&files, &format!("{src}/transport/jwks.rs")).contains("follow"));
    }
    // What the fragment reads is asked from each handler: a route without `token` is refused, on its include.
    let route = p.services[0].routes.last_mut().unwrap();
    route.request = "PlaceOrderBody".into();
    let at = format!(
        "/services/0/routes/{}/steps/0",
        p.services[0].routes.len() - 1
    );
    let refused = sb_model::validate(&p);
    assert!(
        refused
            .iter()
            .any(|d| d.severity == sb_model::Severity::Error && d.path.starts_with(&at)),
        "{refused:?}"
    );
}

/// Measures, in every flow of the first service, the first step of each of a few kinds (a heavy one, a query, an
/// answer, a refusal, a condition, a loop), and sends the numbers everywhere.
fn with_metrics(p: &mut Project) {
    use sb_model::{MetricsExporter, Step};
    p.metrics.exporters = vec![
        MetricsExporter::Loki,
        MetricsExporter::Prometheus,
        MetricsExporter::Otlp,
    ];
    fn mark(steps: &mut [Step], seen: &mut std::collections::BTreeSet<&'static str>) {
        for step in steps {
            let kind = match step {
                Step::HashPassword { .. } => Some("hash_password"),
                Step::VerifyPassword { .. } => Some("verify_password"),
                Step::Sql { .. } => Some("query"),
                Step::Respond { .. } => Some("answer"),
                Step::Fail { .. } => Some("refusal"),
                Step::Branch { .. } => Some("condition"),
                Step::ForEach { .. } => Some("each"),
                Step::Publish { .. } => Some("publish"),
                Step::VerifyJwt { .. } => Some("token"),
                _ => None,
            };
            if let Some(kind) = kind
                && seen.insert(kind)
            {
                step.set_metric(Some(kind.to_string()));
            }
            match step {
                Step::Branch {
                    then, otherwise, ..
                } => {
                    mark(then, seen);
                    mark(otherwise, seen);
                }
                Step::ForEach { steps, .. } => mark(steps, seen),
                _ => {}
            }
        }
    }
    let svc = &mut p.services[0];
    // Per flow, so that a kind is measured where it is the last step and where it is not.
    for steps in svc
        .rpcs
        .iter_mut()
        .map(|h| &mut h.steps)
        .chain(svc.routes.iter_mut().map(|h| &mut h.steps))
        .chain(svc.consumers.iter_mut().map(|h| &mut h.steps))
        .chain(svc.jobs.iter_mut().map(|h| &mut h.steps))
    {
        mark(steps, &mut Default::default());
    }
}

#[test]
fn a_measured_step_is_timed_and_the_service_starts_the_exporters_of_the_project() {
    let mut p = project();
    // Without a metric, nothing of it is generated.
    let plain = generate(&p).unwrap();
    assert!(
        !plain
            .iter()
            .any(|f| f.path.starts_with(ORDERS) && f.content.contains("eda_runtime::metrics"))
    );
    assert!(!text(&plain, "services/orders/Cargo.toml").contains("metrics"));

    with_metrics(&mut p);
    let files = generate(&p).unwrap();
    let main = text(&files, &format!("{ORDERS}/main.rs"));
    assert!(
        main.contains(
            "eda_runtime::metrics::init(\"Orders\", &[eda_runtime::metrics::Exporter::Prometheus, \
             eda_runtime::metrics::Exporter::Otlp, eda_runtime::metrics::Exporter::Loki], 9464);"
        ),
        "{main}"
    );
    assert!(text(&files, "services/orders/Cargo.toml").contains("\"metrics-push\""));
    // The second service measures no step, but it has a consumer, whose dead-letter topic is measured.
    assert!(text(&files, &format!("{PAYMENTS}/main.rs")).contains("eda_runtime::metrics::init("));
    // Without one, it starts nothing and builds nothing more.
    let mut alone = p.clone();
    alone.services[1].consumers.clear();
    let without = generate(&alone).unwrap();
    assert!(!text(&without, &format!("{PAYMENTS}/main.rs")).contains("metrics"));
    assert!(!text(&without, "services/payments/Cargo.toml").contains("metrics"));
    assert!(
        text(&files, "runtime/src/lib.rs")
            .contains("#[cfg(feature = \"metrics\")]\npub mod metrics;")
    );

    let flows: String = files
        .iter()
        .filter(|f| f.path.starts_with(&format!("{ORDERS}/flows")))
        .map(|f| f.content.as_str())
        .collect();
    // A step is timed from before its code to after it; an answer and a refusal are counted at once.
    assert!(
        flows.contains("= eda_runtime::metrics::measure(\"hash_password\");"),
        "no hash"
    );
    assert!(flows.contains("eda_runtime::metrics::measure(\"answer\").done();"));
    assert!(flows.contains("drop(eda_runtime::metrics::measure(\"refusal\"));"));
    // Each handler of a measured service also times the wait for its connection and its commit.
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = line(&flows);
    let handler = sb_model::names::snake(&p.services[0].rpcs[0].name);
    for wanted in [
        format!(
            "let __tx_run = eda_runtime::metrics::measure(\"{handler}__tx_begin\"); \
             let __place = eda_runtime::write_place().await?; \
             let mut tx = ctx.db.begin().await?; __tx_run.done();"
        ),
        format!(
            "let __tx_run = eda_runtime::metrics::measure(\"{handler}__tx_commit\"); \
             tx.commit().await?; __tx_run.done();"
        ),
    ] {
        assert!(flat.contains(&wanted), "{wanted}\n{flows}");
    }
    // No commit is left out.
    assert_eq!(
        flows.matches("tx.commit()").count(),
        flows.matches("__tx_commit\")").count()
    );
    let timed = flows.matches("= eda_runtime::metrics::measure(").count()
        - flows.matches("let __tx_run = ").count();
    assert!(timed > 3);
    assert_eq!(flows.matches("#[allow(unreachable_code)]\n").count(), timed);

    // Prometheus alone: no HTTP client for it.
    p.metrics.exporters = vec![sb_model::MetricsExporter::Prometheus];
    let files = generate(&p).unwrap();
    let cargo = text(&files, "services/orders/Cargo.toml");
    assert!(
        cargo.contains("\"metrics\"") && !cargo.contains("metrics-push"),
        "{cargo}"
    );
    // No exporter: the names stay in the project, nothing is measured.
    p.metrics.exporters.clear();
    let files = generate(&p).unwrap();
    assert!(
        !files
            .iter()
            .any(|f| f.path.starts_with(ORDERS) && f.content.contains("eda_runtime::metrics"))
    );
}
