//! What a consumer that is `idempotentOn` waits for at its commit: the disk, unless its run left nothing but the record of the
//! event.

use std::path::Path;

use serde_json::{Value, json};

use crate::generate;
use sb_model::{Project, sample};

/// A service that keeps the name of the articles in its lines, and follows the topic that renames them with these steps.
fn project(steps: Value) -> Project {
    let text =
        |name: &str, tag: u32| json!({ "name": name, "type": { "kind": "string" }, "tag": tag });
    let fields =
        |names: &[&str]| -> Vec<Value> { names.iter().zip(1..).map(|(n, i)| text(n, i)).collect() };
    let project: Project = serde_json::from_value(json!({
        "schemaVersion": sb_model::SCHEMA_VERSION,
        "name": "marks",
        "messages": [
            { "name": "ArticleEnregistre", "kind": "event", "fields": fields(&["event_id", "id", "name"]) },
            { "name": "LigneRow", "kind": "api", "fields": fields(&["product_id", "product_name"]) }
        ],
        "topics": [{ "name": "article.enregistre", "message": "ArticleEnregistre", "keyField": "id" }],
        "services": [{
            "name": "Achats",
            "port": 50051,
            "tables": [{ "name": "lignes", "columns": [
                { "name": "product_id", "type": "string", "primaryKey": true },
                { "name": "product_name", "type": "string" }
            ] }],
            "consumers": [{
                "name": "suivre_article", "topic": "article.enregistre", "idempotentOn": "event_id", "steps": steps
            }]
        }]
    }))
    .unwrap();
    let diagnostics = sb_model::validate(&project);
    assert!(!sb_model::has_errors(&diagnostics), "{diagnostics:?}");
    project
}

/// `update lignes set product_name = input.name where product_id = input.id`.
fn rename(id: &str) -> Value {
    json!({
        "type": "sql", "id": id, "op": "update", "table": "lignes",
        "where": [{ "column": "product_id", "op": "eq", "value": { "kind": "path", "path": "input.id" } }],
        "values": [{ "field": "product_name", "value": { "kind": "path", "path": "input.name" } }]
    })
}

/// The same, which gives the rows back.
fn rename_and_read(id: &str) -> Value {
    let mut step = rename(id);
    step["bind"] = json!("touched");
    step["many"] = json!(true);
    step["into"] = json!("LigneRow");
    step["columns"] = json!(["product_id", "product_name"]);
    step
}

fn branch(id: &str, then: Value) -> Value {
    json!({
        "type": "branch", "id": id, "then": then,
        "condition": { "kind": "empty", "value": { "kind": "path", "path": "input.name" } }
    })
}

/// The flow of the consumer, its spaces folded.
fn flow(steps: Value) -> String {
    generate(&project(steps))
        .unwrap()
        .into_iter()
        .find(|f| f.path == "services/achats/src/flows/consumers.rs")
        .unwrap()
        .content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

const ASKS: &str = "let mut __changed = false;";
const RELAXES: &str = "if !__changed { eda_runtime::dedup::commit_without_waiting(&mut tx).await?; } tx.commit().await?;";

#[test]
fn a_run_that_changed_no_row_does_not_wait_for_the_disk() {
    let flow = flow(json!([rename("s1"), branch("b1", json!([rename("s2")]))]));
    assert_eq!(flow.matches(RELAXES).count(), 1, "{flow}");
    // Every statement says whether it touched a row, in a branch too.
    assert_eq!(
        flow.matches(".execute(&mut *tx) .await? .rows_affected() > 0;")
            .count()
            + flow
                .matches(".execute(&mut *tx).await?.rows_affected() > 0;")
                .count(),
        2,
        "{flow}"
    );
    assert_eq!(
        flow.matches("__changed |= sqlx::query(").count(),
        2,
        "{flow}"
    );
    // Known only once the event is recorded; the duplicate, which writes nothing, has no WAL to wait for.
    assert!(
        flow.find("return Ok(());").unwrap() < flow.find(ASKS).unwrap(),
        "{flow}"
    );
}

#[test]
fn the_rows_a_write_gives_back_tell_whether_it_changed_one() {
    let flow = flow(json!([rename_and_read("s1")]));
    assert!(flow.contains("__changed |= !touched.is_empty();"), "{flow}");
    assert!(flow.contains(RELAXES), "{flow}");
}

#[test]
fn a_step_that_leaves_a_trace_elsewhere_keeps_the_commit_as_it_was() {
    // Rust of the project's own: what it does is not known.
    let code = json!({ "type": "code", "id": "c1", "code": "let _ = &mut tx;" });
    // On every path: there is nothing to ask at the commit.
    let always = flow(json!([rename("s1"), code]));
    assert!(
        !always.contains("__changed") && !always.contains("commit_without_waiting"),
        "{always}"
    );
    // On some paths: they say so before the step runs.
    let rare = flow(json!([rename("s1"), branch("b1", json!([code]))]));
    assert!(rare.contains("__changed = true; // custom code"), "{rare}");
    assert!(rare.contains(RELAXES), "{rare}");
    // An insert that does not fail has written its row.
    let insert = json!({
        "type": "sql", "id": "s1", "op": "insert", "table": "lignes",
        "values": [
            { "field": "product_id", "value": { "kind": "path", "path": "input.id" } },
            { "field": "product_name", "value": { "kind": "path", "path": "input.name" } }
        ]
    });
    assert!(!flow(json!([insert])).contains("__changed"));
}

#[test]
fn a_consumer_that_is_not_idempotent_has_no_record_to_relax() {
    let mut p = project(json!([rename("s1")]));
    p.services[0].consumers[0].idempotent_on = None;
    let files = generate(&p).unwrap();
    let flow = files
        .iter()
        .find(|f| f.path.ends_with("flows/consumers.rs"))
        .unwrap();
    assert!(!flow.content.contains("__changed"), "{}", flow.content);
}

/// Keeps the export under `target/export-marks`, to build it and play it on a real PostgreSQL:
/// `cargo test -p sb-codegen -- --ignored keeps_a_marks_export`.
#[test]
#[ignore]
fn keeps_a_marks_export() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/export-marks");
    crate::write_to_dir(&generate(&project(json!([rename("s1")]))).unwrap(), &dir).unwrap();
}

#[test]
fn a_consumer_tries_again_as_it_says_and_the_service_answers_for_its_dead_letters() {
    let mut p = sample::orders();
    p.metrics.exporters = vec![sb_model::MetricsExporter::Prometheus];
    let get = |p: &Project, path: &str| {
        let files = generate(p).unwrap();
        files
            .iter()
            .find(|f| f.path == path)
            .unwrap()
            .content
            .clone()
    };
    let kafka = "services/payments/src/transport/kafka.rs";
    let code = get(&p, kafka);
    assert!(
        code.contains("topics::ORDERS_CREATED, eda_runtime::Retry::default(), move |event|"),
        "{code}"
    );
    assert!(code.contains("eda_runtime::dead_letters::Source::of::<pb::OrderCreated>(topics::ORDERS_CREATED, \"payments-on_order_created\")"), "{code}");
    p.services[1].consumers[0].retry = Some(sb_model::ConsumerRetry {
        attempts: 4,
        backoff_ms: 200,
        max_backoff_ms: 5_000,
    });
    assert!(get(&p, kafka).contains("eda_runtime::Retry::new(4, 200, 5000)"));
    // It measures no step, but it has a dead-letter topic to measure.
    let main = get(&p, "services/payments/src/main.rs");
    let at = |s: &str| main.find(s).unwrap_or_else(|| panic!("{s}\n{main}"));
    assert!(at("dead_letters::command(") < at("metrics::init("));
    assert!(get(&p, "services/payments/Cargo.toml").contains("\"metrics\""));
    // A service without consumers has none of it.
    assert!(!get(&p, "services/orders/src/main.rs").contains("dead_letters"));
}

/// What `onFail` publishes is committed with the record of the event: an error after that would park an event noted as done.
#[test]
fn a_refusal_told_by_an_event_is_a_handling() {
    let refuse = |idempotent: bool| {
        let mut p = sample::orders();
        let consumer = &mut p.services[1].consumers[0];
        consumer.idempotent_on = idempotent.then(|| "order_id".into());
        consumer.steps = vec![
            serde_json::from_value(serde_json::json!({
                "type": "verifyPassword", "id": "v", "bind": "ok", "password": {"kind": "path", "path": "input.order_id"},
                "stored": {"kind": "path", "path": "input.order_id"},
                "onFail": {
                    "publish": {"topic": "payments.failed", "payload": []},
                    "fail": {"status": 409, "message": "no"},
                },
            }))
            .unwrap(),
        ];
        let files = generate(&p).unwrap();
        let path = "services/payments/src/flows/consumers.rs";
        files
            .iter()
            .find(|f| f.path == path)
            .unwrap()
            .content
            .clone()
    };
    let code = refuse(true);
    let after = &code[code.find("PAYMENTS_FAILED").unwrap()..];
    assert!(!after.contains("return Err("), "{after}");
    assert!(after.contains("return Ok(());"), "{after}");
    assert!(refuse(false).contains("return Err(error.into());"));
}
