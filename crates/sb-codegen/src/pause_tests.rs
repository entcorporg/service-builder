//! A slow step (a password to hash, its turn to wait for, another service) does not hold a connection of the pool as long as
//! the flow has only read; from its first write on, everything stays in one transaction.

use std::path::Path;

use serde_json::{Value, json};

use crate::generate;
use sb_model::Project;

/// A service with accounts, a route with these steps, and another service it can call.
fn project(steps: &Value) -> Project {
    let text =
        |name: &str, tag: u32| json!({ "name": name, "type": { "kind": "string" }, "tag": tag });
    let fields =
        |names: &[&str]| -> Vec<Value> { names.iter().zip(1..).map(|(n, i)| text(n, i)).collect() };
    let project: Project = serde_json::from_value(json!({
        "schemaVersion": sb_model::SCHEMA_VERSION,
        "name": "pauses",
        "messages": [
            { "name": "Creds", "kind": "api", "fields": fields(&["email", "password"]) },
            { "name": "Account", "kind": "api", "fields": fields(&["email", "password_hash"]) },
            { "name": "Done", "kind": "api", "fields": fields(&["email"]) },
            { "name": "LoginFailed", "kind": "event", "fields": fields(&["event_id", "email"]) },
            { "name": "PingIn", "kind": "proto", "fields": fields(&["email"]) },
            { "name": "PingOut", "kind": "proto", "fields": fields(&["email"]) }
        ],
        "topics": [{ "name": "login.failed", "message": "LoginFailed", "keyField": "email", "producers": ["Auth"] }],
        "services": [
            {
                "name": "Auth",
                "port": 50051,
                "httpPort": 8080,
                "tables": [{ "name": "accounts", "columns": [
                    { "name": "email", "type": "string", "primaryKey": true },
                    { "name": "password_hash", "type": "string" }
                ] }],
                "routes": [{
                    "name": "enter", "method": "post", "path": "/enter", "request": "Creds", "response": "Done", "steps": steps
                }]
            },
            {
                "name": "Other",
                "port": 50052,
                "rpcs": [{ "name": "Ping", "request": "PingIn", "response": "PingOut", "steps": [
                    { "type": "respond", "id": "p1", "fields": [{ "field": "email", "value": path("input.email") }] }
                ] }]
            }
        ]
    }))
    .unwrap();
    let diagnostics = sb_model::validate(&project);
    assert!(!sb_model::has_errors(&diagnostics), "{diagnostics:?}");
    project
}

fn path(path: &str) -> Value {
    json!({ "kind": "path", "path": path })
}

fn select(id: &str, bind: &str) -> Value {
    json!({
        "type": "sql", "id": id, "op": "select", "table": "accounts", "bind": bind, "into": "Account", "many": true,
        "columns": ["email", "password_hash"],
        "where": [{ "column": "email", "op": "eq", "value": path("input.email") }]
    })
}

fn update(id: &str) -> Value {
    json!({
        "type": "sql", "id": id, "op": "update", "table": "accounts",
        "where": [{ "column": "email", "op": "eq", "value": path("input.email") }],
        "values": [{ "field": "password_hash", "value": path("input.password") }]
    })
}

fn hash(id: &str, bind: &str) -> Value {
    json!({
        "type": "hashPassword", "id": id, "input": path("input.password"), "bind": bind,
        "maxConcurrent": 4, "concurrencyGroup": "argon2"
    })
}

/// A password check whose refusal is an event, with Rust in it.
fn verify(id: &str) -> Value {
    json!({
        "type": "verifyPassword", "id": id, "password": path("input.password"), "stored": path("input.password"), "bind": "ok",
        "maxConcurrent": 4, "concurrencyGroup": "argon2",
        "onFail": {
            "publish": { "topic": "login.failed", "payload": [
                { "field": "event_id", "value": { "kind": "raw", "code": "eda_runtime::new_id()" } },
                { "field": "email", "value": path("input.email") }
            ] },
            "fail": { "status": 401, "message": "no" }
        }
    })
}

/// A refusal that leaves an event, with Rust in it.
fn refuse(id: &str) -> Value {
    json!({
        "type": "fail", "id": id, "status": 403, "code": "SUSPENDU", "message": "no",
        "publish": verify("v")["onFail"]["publish"]
    })
}

fn call(id: &str) -> Value {
    json!({
        "type": "callRpc", "id": id, "service": "Other", "method": "Ping",
        "request": [{ "field": "email", "value": path("input.email") }]
    })
}

fn branch(id: &str, then: Value, otherwise: Value) -> Value {
    json!({
        "type": "branch", "id": id, "then": then, "otherwise": otherwise,
        "condition": { "kind": "empty", "value": path("input.email") }
    })
}

fn each(id: &str, steps: Value) -> Value {
    json!({ "type": "forEach", "id": id, "item": "row", "list": path("rows"), "steps": steps })
}

fn respond() -> Value {
    json!({ "type": "respond", "id": "end", "fields": [{ "field": "email", "value": path("input.email") }] })
}

/// The flow of the route, its spaces folded.
fn flow(steps: &Value) -> String {
    generate(&project(steps))
        .unwrap()
        .into_iter()
        .find(|f| f.path == "services/auth/src/flows/api/enter.rs")
        .unwrap()
        .content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the flow does with its transaction and its slow steps, in the order of its code.
fn story(steps: &Value) -> Vec<&'static str> {
    let flow = flow(steps);
    let mut found: Vec<(usize, &str)> = [
        ("write_place().await?", "place"),
        ("ctx.db.begin()", "begin"),
        ("tx.commit()", "commit"),
        ("tx.rollback()", "rollback"),
        ("crypto::hash_password(", "hash"),
        ("crypto::verify_password(", "verify"),
        (".ping(", "call"),
        (".fetch_all(&mut *tx)", "read"),
        (".execute(&mut *tx)", "write"),
        ("outbox::enqueue(&mut tx", "event"),
    ]
    .iter()
    .flat_map(|(code, name)| flow.match_indices(code).map(move |(at, _)| (at, *name)))
    .collect();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

fn held(steps: &Value) -> Vec<String> {
    sb_model::validate(&project(steps))
        .into_iter()
        .filter(|d| d.code == "W_SLOW_STEP_AFTER_WRITE")
        .map(|d| d.path)
        .collect()
}

#[test]
fn a_flow_that_has_only_read_gives_its_connection_back_while_it_hashes() {
    let steps = json!([
        select("s1", "rows"),
        hash("h1", "h"),
        update("s2"),
        respond()
    ]);
    assert_eq!(
        story(&steps),
        [
            "begin", "read", "commit", "hash", "place", "begin", "write", "commit"
        ],
    );
    assert_eq!(held(&steps), [""; 0]);
    // Two in a row: once.
    let steps = json!([
        select("s1", "rows"),
        hash("h1", "h"),
        hash("h2", "g"),
        update("s2"),
        respond()
    ]);
    assert_eq!(
        story(&steps),
        [
            "begin", "read", "commit", "hash", "hash", "place", "begin", "write", "commit"
        ],
    );
}

#[test]
fn from_its_first_write_on_a_flow_keeps_one_transaction_and_the_validation_says_what_it_costs() {
    let steps = json!([
        select("s1", "rows"),
        update("s2"),
        hash("h1", "h"),
        update("s3"),
        respond()
    ]);
    assert_eq!(
        story(&steps),
        ["place", "begin", "read", "write", "hash", "write", "commit"],
    );
    assert_eq!(held(&steps), ["/services/0/routes/0/steps/2"]);
    // A lock is worth nothing once its transaction has ended.
    let mut locking = select("s1", "rows");
    locking["lock"] = json!("update");
    let steps = json!([locking, call("c1"), update("s2"), respond()]);
    assert_eq!(
        story(&steps),
        ["place", "begin", "read", "call", "write", "commit"],
    );
    assert_eq!(held(&steps), ["/services/0/routes/0/steps/1"]);
    // Rust of the project's own may have written.
    let code = json!({ "type": "code", "id": "c0", "code": "let _ = &mut tx;" });
    let steps = json!([code, hash("h1", "h"), update("s2"), respond()]);
    assert_eq!(story(&steps), ["place", "begin", "hash", "write", "commit"]);
    assert_eq!(held(&steps), ["/services/0/routes/0/steps/1"]);
    // Written in an arm that goes on: kept. In one that answers: it is over.
    let wrote = |then: Value| {
        json!([
            select("s1", "rows"),
            branch("b1", then, json!([])),
            hash("h1", "h"),
            update("s3"),
            respond()
        ])
    };
    assert_eq!(
        held(&wrote(json!([update("s2")]))),
        ["/services/0/routes/0/steps/2"]
    );
    let mut early = respond();
    early["id"] = json!("early");
    assert_eq!(held(&wrote(json!([update("s2"), early]))), [""; 0]);
}

#[test]
fn a_refused_password_opens_a_transaction_for_its_event_and_a_right_one_goes_on_without() {
    let steps = json!([select("s1", "rows"), verify("v1"), update("s2"), respond()]);
    assert_eq!(
        story(&steps),
        [
            "begin", "read", "commit", "verify", // refused
            "place", "begin", "event", "commit", // right
            "place", "begin", "write", "commit"
        ],
    );
    // The event and its commit come before the refusal.
    let flow = flow(&steps);
    assert!(
        flow.find("outbox::enqueue").unwrap()
            < flow
                .find("HttpError::new( 401")
                .or(flow.find("HttpError::new(401"))
                .unwrap(),
        "{flow}"
    );
    // Nothing read before: the check runs without any transaction, and a right password never opens one.
    assert_eq!(
        story(&json!([verify("v1"), respond()])),
        ["verify", "place", "begin", "event", "commit"],
    );
}

#[test]
fn a_refusal_commits_its_event_alone_and_never_holds_two_connections() {
    let refused = |id: &str| branch(id, json!([refuse("f1")]), json!([]));
    // Only read so far: what was read is given back before the wait for a place, as for any write.
    let steps = json!([select("s1", "rows"), refused("b1"), respond()]);
    assert_eq!(
        story(&steps),
        [
            "begin", "read", "commit", "place", "begin", "event", "commit", // refused
            "commit"
        ],
    );
    let api = flow(&steps);
    let (event, answer) = (
        api.find("outbox::enqueue").unwrap(),
        api.find("return Err(error.into())").unwrap(),
    );
    assert!(
        event < answer && api[event..answer].contains("outbox::wake()"),
        "{api}"
    );
    assert!(!api[answer..].contains("outbox::wake()"), "{api}");
    // The place is held from the start when every path writes: the transaction of the flow does.
    assert_eq!(
        story(&json!([
            select("s1", "rows"),
            refused("b1"),
            update("s2"),
            respond()
        ])),
        [
            "place", "begin", "read", "event", "commit", "write", "commit"
        ],
    );
    // Something is written: undone first, then the event in a transaction of its own.
    assert_eq!(
        story(&json!([update("s1"), refused("b1"), respond()])),
        [
            "place", "begin", "write", "rollback", "begin", "event", "commit", "commit"
        ],
    );
    // No transaction yet, or given back during a slow step.
    assert_eq!(
        story(&json!([refused("b1"), respond()])),
        ["place", "begin", "event", "commit"],
    );
    assert_eq!(
        story(&json!([
            select("s1", "rows"),
            hash("h1", "h"),
            refused("b1"),
            respond()
        ])),
        [
            "begin", "read", "commit", "hash", "place", "begin", "event", "commit"
        ],
    );
    // In a loop, a refusal is no reason to take a place before the first turn.
    assert_eq!(
        story(&json!([
            select("s1", "rows"),
            hash("h1", "h"),
            each("e1", json!([refused("b1")])),
            respond()
        ])),
        [
            "begin", "read", "commit", "hash", "place", "begin", "event", "commit"
        ],
    );
    // Without an event, nothing changes: the refusal drops the transaction.
    let mut plain = refuse("f1");
    plain.as_object_mut().unwrap().remove("publish");
    assert_eq!(
        story(&json!([
            select("s1", "rows"),
            branch("b1", json!([plain]), json!([])),
            respond()
        ])),
        ["begin", "read", "commit"],
    );
}

#[test]
fn the_event_of_a_refusal_is_checked_like_a_publish_and_counts_as_one() {
    let mut p = project(&json!([
        branch("b1", json!([refuse("f1")]), json!([])),
        respond()
    ]));
    let codes = |p: &Project| -> Vec<String> {
        let found = sb_model::validate(p);
        found
            .into_iter()
            .map(|d| format!("{} {}", d.code, d.path))
            .collect()
    };
    // The service is a producer that publishes: only by refusing.
    assert_eq!(codes(&p), ["W_TOPIC_NO_CONSUMER /topics/0"]);
    let files = generate(&p).unwrap();
    let relay = |f: &str| f.starts_with("services/auth/") && f.ends_with("outbox.rs");
    assert!(files.iter().any(|f| relay(&f.path)));
    p.topics[0].producers.clear();
    let at = "/services/0/routes/0/steps/0/then/0/publish/topic";
    assert!(
        codes(&p).contains(&format!("E_NOT_PRODUCER {at}")),
        "{:?}",
        codes(&p)
    );
}

#[test]
fn a_refused_passkey_can_leave_an_event_and_answer_its_own_way() {
    let mut login = json!({
        "type": "passkeyLoginFinish", "id": "k1", "stateId": path("input.email"), "credential": path("input.password"),
        "bind": "account"
    });
    let plain = flow(&json!([login, respond()]));
    assert!(
        plain.contains("let account: String = eda_runtime::webauthn::login_finish("),
        "{plain}"
    );
    login["onFail"] = verify("v")["onFail"].clone();
    let steps = json!([login, respond()]);
    assert_eq!(
        story(&steps),
        ["place", "begin", "event", "commit", "commit"]
    );
    let api = flow(&steps);
    // A failure of the database is not a refusal: it goes up as it is.
    let order = [
        "match eda_runtime::webauthn::login_finish(",
        "is_none() { return Err(refusal); }",
        "outbox::enqueue",
        "tx.commit()",
        "HttpError::new(401, \"no\")",
    ]
    .map(|code| api.find(code).unwrap_or_else(|| panic!("{code}: {api}")));
    assert!(order.is_sorted(), "{api}");
}

#[test]
fn a_slow_step_in_an_arm_or_a_loop_leaves_the_transaction_as_the_rest_expects_it() {
    // Only the arm that waits pays for it, and what follows finds the transaction open.
    assert_eq!(
        story(&json!([
            select("s1", "rows"),
            branch("b1", json!([call("c1")]), json!([])),
            select("s2", "again"),
            respond()
        ])),
        ["begin", "read", "commit", "call", "begin", "read", "commit"],
    );
    // A loop of calls gives the connection back once, before it.
    assert_eq!(
        story(&json!([
            select("s1", "rows"),
            each("e1", json!([call("c1")])),
            respond()
        ])),
        ["begin", "read", "commit", "call"],
    );
    // One that reads too, at each turn.
    assert_eq!(
        story(&json!([
            select("s1", "rows"),
            each("e1", json!([call("c1"), select("s2", "more")])),
            respond()
        ])),
        ["begin", "read", "commit", "call", "begin", "read", "commit"],
    );
    // One that writes has written since its second turn.
    let steps = json!([
        select("s1", "rows"),
        each("e1", json!([call("c1"), update("s2")])),
        respond()
    ]);
    assert_eq!(
        story(&steps),
        ["place", "begin", "read", "call", "write", "commit"],
    );
    assert_eq!(held(&steps), ["/services/0/routes/0/steps/1/steps/0"]);
}

/// Keeps under `target/export-pauses` the flows above that move the transaction, each a route, to compile them and play them:
/// `cargo test -p sb-codegen -- --ignored keeps_a_pauses_export`.
#[test]
#[ignore]
fn keeps_a_pauses_export() {
    let all = [
        json!([
            select("s1", "rows"),
            hash("h1", "h"),
            update("s2"),
            respond()
        ]),
        json!([select("s1", "rows"), verify("v1"), update("s2"), respond()]),
        json!([verify("v1"), respond()]),
        json!([
            select("s1", "rows"),
            verify("v1"),
            select("s2", "again"),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            branch("b1", json!([call("c1")]), json!([hash("h1", "h")])),
            update("s2"),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            each("e1", json!([call("c1")])),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            each("e1", json!([call("c1"), select("s2", "more")])),
            update("s3"),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            each("e1", json!([call("c1"), update("s2")])),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            hash("h1", "h"),
            branch("b1", json!([update("s2")]), json!([select("s3", "x")])),
            hash("h2", "g"),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            hash("h1", "h"),
            branch("b1", json!([update("s2")]), json!([update("s3")])),
            respond()
        ]),
        // What `fail` leaves behind: from a read, from a write, from nothing, after a pause, in a loop, once an arm may have
        // written.
        json!([
            select("s1", "rows"),
            branch("b1", json!([refuse("f1")]), json!([])),
            respond()
        ]),
        json!([
            update("s1"),
            branch("b1", json!([refuse("f1")]), json!([])),
            respond()
        ]),
        json!([refuse("f1")]),
        json!([
            select("s1", "rows"),
            hash("h1", "h"),
            branch("b1", json!([refuse("f1")]), json!([])),
            update("s2"),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            hash("h1", "h"),
            each(
                "e1",
                json!([branch("b1", json!([refuse("f1")]), json!([]))])
            ),
            respond()
        ]),
        json!([
            select("s1", "rows"),
            branch("b1", json!([]), json!([update("s2")])),
            each("e1", json!([refuse("f1")])),
            respond()
        ]),
        json!([
            {
                "type": "passkeyLoginFinish", "id": "k1", "stateId": path("input.email"),
                "credential": path("input.password"), "bind": "account", "onFail": verify("v")["onFail"]
            },
            respond()
        ]),
    ];
    let mut p = project(&all[0]);
    let first = p.services[0].routes[0].clone();
    for (i, steps) in all.iter().enumerate().skip(1) {
        let mut route = first.clone();
        route.name = format!("enter{i}");
        route.path = format!("/enter{i}");
        route.steps = project(steps).services[0].routes[0].steps.clone();
        p.services[0].routes.push(route);
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/export-pauses");
    crate::write_to_dir(&generate(&p).unwrap(), &dir).unwrap();
}
