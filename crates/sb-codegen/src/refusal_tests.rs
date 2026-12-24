//! A refusal says what blocks: the number of the document that is already open, what is left of an article. The values are in
//! the body, by name, and the message quotes them.

use serde_json::{Value, json};

use crate::generate;
use sb_model::Project;

/// A route that opens a copy of a document: the document is not there, is already open, or the new number is taken.
fn project() -> Value {
    let path = |p: &str| json!({ "kind": "path", "path": p });
    let set = |field: &str, value: Value| json!({ "field": field, "value": value });
    let text =
        |name: &str, tag: u32| json!({ "name": name, "type": { "kind": "string" }, "tag": tag });
    // An operation that may overflow: the generated code has a `?`.
    let left = || {
        let one = json!({ "kind": "literal", "value": 1 });
        json!({ "kind": "call", "func": "add", "args": [path("doc.remaining"), one] })
    };
    let steps = json!([
        {
            "type": "sql", "id": "s1", "op": "select", "table": "documents", "bind": "doc",
            "columns": ["number", "status", "place", "remaining"],
            "where": [{ "column": "number", "op": "eq", "value": path("input.number") }],
            "missing": {
                "status": 404, "code": "INTROUVABLE", "message": "le document {numero} n'existe pas",
                "params": [set("numero", path("input.number"))]
            }
        },
        {
            "type": "branch", "id": "s2",
            "condition": {
                "kind": "compare", "left": path("doc.status"), "op": "eq",
                "right": { "kind": "literal", "value": "open" }
            },
            "then": [{
                "type": "fail", "id": "s3", "status": 409, "code": "DEJA_EN_COURS",
                "message": "le document {numero} est déjà en cours, {{reste}} {reste}",
                "params": [
                    set("numero", path("doc.number")),
                    set("reste", left()),
                    set("lieu", path("doc.place"))
                ]
            }],
            "otherwise": []
        },
        {
            "type": "sql", "id": "s4", "op": "insert", "table": "documents",
            "values": [
                set("number", path("input.copy")),
                set("status", json!({ "kind": "literal", "value": "open" })),
                set("remaining", path("doc.remaining"))
            ],
            "onConflict": [{
                "constraint": "documents_pkey", "status": 409, "code": "NUMERO_PRIS",
                "message": "le numéro {numero} est pris",
                "params": [
                    set("numero", path("input.copy")),
                    set("reste", left())
                ]
            }]
        },
        { "type": "respond", "id": "s5", "fields": [set("number", path("input.copy"))] }
    ]);
    json!({
        "schemaVersion": sb_model::SCHEMA_VERSION,
        "name": "refusals",
        "messages": [
            { "name": "OpenRequest", "kind": "api", "fields": [text("number", 1), text("copy", 2)] },
            { "name": "OpenAnswer", "kind": "api", "fields": [text("number", 1)] }
        ],
        "services": [{
            "name": "Docs",
            "port": 50051,
            "httpPort": 8080,
            "tables": [{
                "name": "documents",
                "columns": [
                    { "name": "number", "type": "string", "primaryKey": true },
                    { "name": "status", "type": "string" },
                    { "name": "place", "type": "string", "nullable": true },
                    { "name": "remaining", "type": "int64" }
                ]
            }],
            "routes": [{
                "name": "open", "method": "post", "path": "/open", "request": "OpenRequest", "response": "OpenAnswer",
                "steps": steps
            }]
        }]
    })
}

const FAIL: &str = "/services/0/routes/0/steps/1/then/0";

fn read(project: &Value) -> Project {
    serde_json::from_value(project.clone()).unwrap()
}

/// The diagnostics of the project once `key` of the refusal is replaced.
fn told(key: &str, value: Value) -> Vec<String> {
    let mut p = project();
    p.pointer_mut(FAIL).unwrap()[key] = value;
    let found = sb_model::validate(&read(&p));
    found
        .into_iter()
        .map(|d| format!("{} {}", d.code, d.path))
        .collect()
}

fn output(project: &Value, path: &str) -> String {
    let files = generate(&read(project)).unwrap();
    let file = files.into_iter().find(|f| f.path == path).unwrap();
    file.content
}

#[test]
fn a_refusal_gives_its_values_and_quotes_them() {
    let p = project();
    assert_eq!(sb_model::validate(&read(&p)), vec![]);
    let api = output(&p, "services/docs/src/flows/api/open.rs");
    let flat = api.split_whitespace().collect::<Vec<_>>().join(" ");
    for expected in [
        r#""le document {} est déjà en cours, {{reste}} {}", __param_0, __param_1"#,
        r#".with_param("numero", &__param_0)"#,
        r#".with_param("lieu", &__param_2)"#,
        r#"let error = error.with_code("DEJA_EN_COURS");"#,
        r#""le document {} n'existe pas", __param_0"#,
        r#""le numéro {} est pris", __param_0"#,
        "HttpError::told(||",
    ] {
        assert!(flat.contains(expected), "{expected}\n{api}");
    }
    let http = output(&p, "services/docs/src/transport/http/mod.rs");
    assert!(http.contains(r#"body.insert("params".into(), self.params.into());"#));
    // The branch of a 5xx answers a generic text, and none of the values.
    let generic = &http[http.find("if status.is_server_error()").unwrap()..];
    let answer = generic.find("return Self").unwrap();
    let answer = &generic[answer..answer + generic[answer..].find(';').unwrap()];
    assert!(answer.contains("params: Default::default()"), "{answer}");
}

#[test]
fn the_values_are_documented() {
    let doc: Value =
        serde_json::from_str(&output(&project(), "services/docs/openapi.json")).unwrap();
    let conflict = &doc["paths"]["/open"]["post"]["responses"]["409"]["description"];
    let conflict = conflict.as_str().unwrap();
    assert!(
        conflict.contains("(code `DEJA_EN_COURS`, params `numero`, `reste`, `lieu`)"),
        "{conflict}"
    );
    assert!(conflict.contains("(code `NUMERO_PRIS`, params `numero`, `reste`)"));
    let params = &doc["components"]["schemas"]["ErrorBody"]["properties"]["params"];
    assert_eq!(params["type"], "object");

    // A 5xx sends none.
    let mut p = project();
    p.pointer_mut(FAIL).unwrap()["status"] = 503.into();
    let doc = output(&p, "services/docs/openapi.json");
    assert!(doc.contains("(code `DEJA_EN_COURS`)"), "{doc}");
}

#[test]
fn without_values_the_message_is_a_fixed_text() {
    let mut p = project();
    let route = p.pointer_mut("/services/0/routes/0/steps").unwrap();
    route[0]["missing"]
        .as_object_mut()
        .unwrap()
        .remove("params");
    route[2]["onConflict"][0]
        .as_object_mut()
        .unwrap()
        .remove("params");
    let fail = p.pointer_mut(FAIL).unwrap();
    fail.as_object_mut().unwrap().remove("params");
    // A brace of an older project stays a brace, and the output of the service is what it was.
    fail["message"] = "l'adresse doit contenir {tracking_number}".into();
    assert_eq!(sb_model::validate(&read(&p)), vec![]);
    let api = output(&p, "services/docs/src/flows/api/open.rs");
    assert!(
        api.contains(r#"HttpError::new(409, "l'adresse doit contenir {tracking_number}")"#),
        "{api}"
    );
    let http = output(&p, "services/docs/src/transport/http/mod.rs");
    assert!(!http.contains("params: "), "{http}");
    assert!(!output(&p, "services/docs/openapi.json").contains("\"params\""));

    // A hole that reads the flow was meant to be filled.
    p.pointer_mut(FAIL).unwrap()["message"] = "le document {doc.number} est en cours".into();
    let found = sb_model::validate(&read(&p));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].code, "W_FAIL_MESSAGE_FIXED");
    assert!(!sb_model::has_errors(&found));
}

#[test]
fn the_values_and_the_message_are_checked() {
    let one = |field: &str, value: Value| json!([{ "field": field, "value": value }]);
    let path = |p: &str| json!({ "kind": "path", "path": p });
    let message = [format!("E_FAIL_PARAMS {FAIL}/message")];
    // A name that is not given, an optional value, a brace left open.
    assert_eq!(told("message", "{doc.number}".into()), message);
    assert_eq!(told("message", "à {lieu}".into()), message);
    assert_eq!(told("message", "le {numero".into()), message);
    // What a value cannot be, and what it cannot read.
    assert!(
        told("params", one("numero", path("doc.ghost")))
            .contains(&format!("E_UNKNOWN_PATH {FAIL}/params/0/value"))
    );
    assert!(
        told("params", one("numero", path("input")))
            .contains(&format!("E_PLAIN_VALUE {FAIL}/params/0/value"))
    );
    assert!(
        told("params", one("Numéro", path("doc.number")))
            .contains(&format!("E_PLAIN_FIELD {FAIL}/params/0/field"))
    );
    let null = json!({ "kind": "literal", "value": null });
    assert!(
        told("params", one("numero", null))
            .contains(&format!("E_FAIL_PARAMS {FAIL}/params/0/value"))
    );

    // The answer of a row that is not there cannot read that row.
    let mut p = project();
    let steps = p.pointer_mut("/services/0/routes/0/steps").unwrap();
    steps[0]["missing"]["params"][0]["value"] = path("doc.number");
    let found = sb_model::validate(&read(&p));
    assert!(
        found
            .iter()
            .any(|d| d.code == "E_UNKNOWN_PATH" && d.path.ends_with("missing/params/0/value")),
        "{found:?}"
    );
}
