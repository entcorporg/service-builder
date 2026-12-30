//! Files shared by every service of the generated workspace.

use sb_model::names::topic_const;
use sb_model::{FieldType, Language, MessageKind, Project, Service};

use crate::GeneratedFile;
use crate::proto;
use crate::service;
use crate::writer::Code;

const RUNTIME_LIB: &str = include_str!("../templates/runtime/lib.rs");
const RUNTIME_OUTBOX: &str = include_str!("../templates/runtime/outbox.rs");
const RUNTIME_DB: &str = include_str!("../templates/runtime/db.rs");
const RUNTIME_DEAD_LETTERS: &str = include_str!("../templates/runtime/dead_letters.rs");
const RUNTIME_OUTAGE: &str = include_str!("../templates/runtime/outage.rs");
const RUNTIME_RETRY: &str = include_str!("../templates/runtime/retry.rs");
const RUNTIME_DEDUP: &str = include_str!("../templates/runtime/dedup.rs");
const RUNTIME_JWT: &str = include_str!("../templates/runtime/jwt.rs");
const RUNTIME_LOGIC: &str = include_str!("../templates/runtime/logic.rs");
const RUNTIME_JOBS: &str = include_str!("../templates/runtime/jobs.rs");
const RUNTIME_CRYPTO: &str = include_str!("../templates/runtime/crypto.rs");
const RUNTIME_CSV: &str = include_str!("../templates/runtime/csv.rs");
const RUNTIME_VALIDATION: &str = include_str!("../templates/runtime/validation.rs");
const RUNTIME_FIELDS: &str = include_str!("../templates/runtime/fields.rs");
const RUNTIME_CURRENCIES: &str = include_str!("../templates/runtime/currencies.rs");
const RUNTIME_TOTP: &str = include_str!("../templates/runtime/totp.rs");
const RUNTIME_LIVE: &str = include_str!("../templates/runtime/live.rs");
const RUNTIME_HTTP_CLIENT: &str = include_str!("../templates/runtime/http_client.rs");
const RUNTIME_S3: &str = include_str!("../templates/runtime/s3.rs");
const RUNTIME_PDF: &str = include_str!("../templates/runtime/pdf.rs");
const RUNTIME_XLSX: &str = include_str!("../templates/runtime/xlsx.rs");
const RUNTIME_WEBAUTHN: &str = include_str!("../templates/runtime/webauthn.rs");
const RUNTIME_WEBHOOK: &str = include_str!("../templates/runtime/webhook.rs");
const RUNTIME_CHALLENGE: &str = include_str!("../templates/runtime/challenge.rs");
const RUNTIME_API_KEY: &str = include_str!("../templates/runtime/api_key.rs");
const RUNTIME_REFRESH: &str = include_str!("../templates/runtime/refresh.rs");
const RUNTIME_CACHE: &str = include_str!("../templates/runtime/cache.rs");
const RUNTIME_SEARCH: &str = include_str!("../templates/runtime/search.rs");
const RUNTIME_RESILIENCE: &str = include_str!("../templates/runtime/resilience.rs");
const RUNTIME_LANGUAGE: &str = include_str!("../templates/runtime/language.rs");
const RUNTIME_LIMIT: &str = include_str!("../templates/runtime/limit.rs");
const RUNTIME_METRICS: &str = include_str!("../templates/runtime/metrics.rs");
const RUNTIME_TRACE: &str = include_str!("../templates/runtime/trace.rs");
const RUNTIME_SEQUENCE: &str = include_str!("../templates/runtime/sequence.rs");
const RUNTIME_SHORT_ID: &str = include_str!("../templates/runtime/short_id.rs");
const RUNTIME_TIME_ZONE: &str = include_str!("../templates/runtime/time_zone.rs");
const RUNTIME_AUDIT: &str = include_str!("../templates/runtime/audit.rs");
const RUNTIME_FLAGS: &str = include_str!("../templates/runtime/flags.rs");
const RUNTIME_HTML: &str = include_str!("../templates/runtime/html.rs");
const RUNTIME_PASSWORD: &str = include_str!("../templates/runtime/password.rs");
const RUNTIME_USAGE: &str = include_str!("../templates/runtime/usage.rs");
const RUNTIME_RATE_LIMIT: &str = include_str!("../templates/runtime/rate_limit.rs");
const CONTRACTS_JSON: &str = include_str!("../templates/contracts/json.rs");
const CONTRACTS_JSON_RAW: &str = include_str!("../templates/contracts/json_raw.rs");
const RUNTIME_GRAPHQL: &str = include_str!("../templates/runtime/graphql.rs");
const RUNTIME_GRAPHQL_GATEWAY: &str = include_str!("../templates/runtime/graphql_gateway.rs");
const RUNTIME_CARGO: &str = include_str!("../templates/runtime/Cargo.toml");

pub fn files(project: &Project) -> Vec<GeneratedFile> {
    let proto_name = proto::proto_file_name(project);
    let mut files = vec![
        GeneratedFile::new("Cargo.toml", root_cargo(project)),
        GeneratedFile::new(".gitignore", "/target\n"),
        GeneratedFile::new("README.md", readme(project)),
        GeneratedFile::new("docker-compose.yml", docker_compose(project)),
        GeneratedFile::new("contracts/Cargo.toml", contracts_cargo(project)),
        GeneratedFile::new("contracts/build.rs", contracts_build(project, &proto_name)),
        GeneratedFile::new("contracts/src/lib.rs", contracts_lib(project)),
        GeneratedFile::new(
            format!("contracts/proto/{proto_name}"),
            proto::generate(project),
        ),
        GeneratedFile::new("runtime/Cargo.toml", runtime_cargo(project)),
        GeneratedFile::new("runtime/src/lib.rs", runtime_lib(project)),
        GeneratedFile::new("runtime/src/outbox.rs", RUNTIME_OUTBOX),
        GeneratedFile::new("runtime/src/db.rs", RUNTIME_DB),
        GeneratedFile::new("runtime/src/crypto.rs", RUNTIME_CRYPTO),
        GeneratedFile::new("runtime/src/csv.rs", RUNTIME_CSV),
        GeneratedFile::new("runtime/src/dead_letters.rs", RUNTIME_DEAD_LETTERS),
        GeneratedFile::new("runtime/src/dedup.rs", RUNTIME_DEDUP),
        GeneratedFile::new("runtime/src/outage.rs", RUNTIME_OUTAGE),
        GeneratedFile::new("runtime/src/retry.rs", RUNTIME_RETRY),
        GeneratedFile::new("runtime/src/jobs.rs", RUNTIME_JOBS),
        GeneratedFile::new("runtime/src/jwt.rs", RUNTIME_JWT),
        GeneratedFile::new("runtime/src/logic.rs", RUNTIME_LOGIC),
        GeneratedFile::new("runtime/src/rate_limit.rs", RUNTIME_RATE_LIMIT),
        GeneratedFile::new("runtime/src/live.rs", RUNTIME_LIVE),
        GeneratedFile::new("runtime/src/s3.rs", RUNTIME_S3),
        GeneratedFile::new("runtime/src/pdf.rs", RUNTIME_PDF),
        GeneratedFile::new("runtime/src/xlsx.rs", RUNTIME_XLSX),
        GeneratedFile::new("runtime/src/http_client.rs", RUNTIME_HTTP_CLIENT),
        GeneratedFile::new("runtime/src/totp.rs", RUNTIME_TOTP),
        GeneratedFile::new("runtime/src/usage.rs", RUNTIME_USAGE),
        GeneratedFile::new("runtime/src/password.rs", RUNTIME_PASSWORD),
        GeneratedFile::new("runtime/src/api_key.rs", RUNTIME_API_KEY),
        GeneratedFile::new("runtime/src/refresh.rs", RUNTIME_REFRESH),
        GeneratedFile::new("runtime/src/cache.rs", RUNTIME_CACHE),
        GeneratedFile::new("runtime/src/search.rs", RUNTIME_SEARCH),
        GeneratedFile::new("runtime/src/html.rs", RUNTIME_HTML),
        GeneratedFile::new("runtime/src/flags.rs", RUNTIME_FLAGS),
        GeneratedFile::new("runtime/src/audit.rs", RUNTIME_AUDIT),
        GeneratedFile::new("runtime/src/time_zone.rs", RUNTIME_TIME_ZONE),
        GeneratedFile::new("runtime/src/sequence.rs", RUNTIME_SEQUENCE),
        GeneratedFile::new("runtime/src/short_id.rs", RUNTIME_SHORT_ID),
        GeneratedFile::new("runtime/src/resilience.rs", RUNTIME_RESILIENCE),
        GeneratedFile::new("runtime/src/language.rs", runtime_language(project)),
        GeneratedFile::new("runtime/src/limit.rs", RUNTIME_LIMIT),
        GeneratedFile::new("runtime/src/metrics.rs", RUNTIME_METRICS),
        GeneratedFile::new("runtime/src/trace.rs", RUNTIME_TRACE),
        GeneratedFile::new("runtime/src/challenge.rs", RUNTIME_CHALLENGE),
        GeneratedFile::new("runtime/src/validation.rs", RUNTIME_VALIDATION),
        GeneratedFile::new("runtime/src/fields.rs", RUNTIME_FIELDS),
        GeneratedFile::new("runtime/src/currencies.rs", RUNTIME_CURRENCIES),
        GeneratedFile::new("runtime/src/webauthn.rs", RUNTIME_WEBAUTHN),
        GeneratedFile::new("runtime/src/webhook.rs", RUNTIME_WEBHOOK),
    ];
    // The events of the project, as AsyncAPI: the counterpart of the OpenAPI document that sits next to each service.
    if let Some(doc) = crate::asyncapi::asyncapi_yaml(project) {
        files.push(GeneratedFile::new("asyncapi.yaml", doc));
    }
    if serves_graphql(project) {
        files.push(GeneratedFile::new(
            "runtime/src/graphql.rs",
            RUNTIME_GRAPHQL,
        ));
    }
    if serves_gateway(project) {
        files.push(GeneratedFile::new(
            "runtime/src/graphql_gateway.rs",
            RUNTIME_GRAPHQL_GATEWAY,
        ));
    }
    if json_adapters(project) {
        files.push(GeneratedFile::new("contracts/src/json.rs", CONTRACTS_JSON));
    }
    if json_raw(project) {
        files.push(GeneratedFile::new(
            "contracts/src/json_raw.rs",
            CONTRACTS_JSON_RAW,
        ));
    }
    files
}

/// Whether a service of the project serves `POST /graphql`: the engine is only built into the runtime then.
fn serves_graphql(project: &Project) -> bool {
    project.services.iter().any(crate::graphql::serves_endpoint)
}

/// Whether a service of the project is a GraphQL gateway (it reads other services): the runtime then has the gateway engine.
fn serves_gateway(project: &Project) -> bool {
    project
        .services
        .iter()
        .any(|s| crate::graphql::is_gateway(s) && crate::graphql::serves_endpoint(s))
}

fn runtime_cargo(project: &Project) -> String {
    if !serves_graphql(project) {
        return RUNTIME_CARGO.to_string();
    }
    let gateway = if serves_gateway(project) {
        "# A gateway (`graphqlSources`) reads other services over HTTP: it needs the HTTP client too.\ngraphql-gateway = [\"graphql\", \"http-client\"]\n"
    } else {
        ""
    };
    let mutations = if project
        .services
        .iter()
        .any(crate::graphql::serves_mutations)
    {
        "# The mutations of `graphql` play the routes of the service over the loopback: they need the HTTP client.\ngraphql-mutations = [\"graphql\", \"http-client\"]\n"
    } else {
        ""
    };
    RUNTIME_CARGO
        .replace(
            "axum = { workspace = true, optional = true }\n",
            "axum = { workspace = true, optional = true }\nasync-graphql = { workspace = true, optional = true }\n",
        )
        .replace(
            "[features]\n",
            &format!(
                "[features]\n# The GraphQL endpoint (`graphql`) brings async-graphql in: only the services that serve it turn this on.\ngraphql = [\"dep:async-graphql\"]\n{gateway}{mutations}"
            ),
        )
}

/// The language the runtime answers in: the one of the project.
fn runtime_language(project: &Project) -> String {
    match project.validation.language {
        Some(Language::Fr) => RUNTIME_LANGUAGE.replace(
            "pub const LANG: Lang = Lang::En;",
            "pub const LANG: Lang = Lang::Fr;",
        ),
        Some(Language::En) | None => RUNTIME_LANGUAGE.to_string(),
    }
}

fn runtime_lib(project: &Project) -> String {
    if !serves_graphql(project) {
        return RUNTIME_LIB.to_string();
    }
    let gateway = if serves_gateway(project) {
        "#[cfg(feature = \"graphql-gateway\")]\npub mod graphql_gateway;\n"
    } else {
        ""
    };
    RUNTIME_LIB.replace(
        "pub mod validation;\n",
        &format!("pub mod validation;\n#[cfg(feature = \"graphql\")]\npub mod graphql;\n{gateway}"),
    )
}

/// The messages that travel as JSON: the API schemas, and the events a mail service renders its mails from.
fn json_messages(project: &Project) -> Vec<&sb_model::Message> {
    let mailed = crate::mta::json_messages(project);
    project
        .messages
        .iter()
        .filter(|m| m.kind == MessageKind::Api || mailed.contains(&m.name))
        .collect()
}

/// Whether a JSON message has a `bytes` or `timestamp` field, which need the adapters of `contracts::json`.
fn json_adapters(project: &Project) -> bool {
    json_messages(project).iter().any(|m| {
        m.fields
            .iter()
            .any(|f| matches!(f.ty, FieldType::Bytes | FieldType::Timestamp))
    })
}

/// Whether a JSON message has a free JSON field, written as the value itself (`contracts::json_raw`).
fn json_raw(project: &Project) -> bool {
    json_messages(project)
        .iter()
        .any(|m| m.fields.iter().any(|f| f.ty == FieldType::Json))
}

/// Whether a schema has a dictionary: they are kept sorted by key, so that what is written is stable.
fn has_maps(project: &Project) -> bool {
    project.messages.iter().any(|m| {
        m.fields
            .iter()
            .any(|f| matches!(f.ty, FieldType::Map { .. }))
    })
}

/// The `serde(with)` module that gives a field its JSON form, if the protobuf type has none of its own.
fn json_adapter(f: &sb_model::Field) -> Option<&'static str> {
    match (&f.ty, f.repeated, f.optional) {
        (FieldType::Json, true, _) => Some("json_raw::value_list"),
        (FieldType::Json, false, true) => Some("json_raw::value_opt"),
        (FieldType::Json, false, false) => Some("json_raw::value"),
        (FieldType::Bytes, true, _) => Some("json::bytes_list"),
        (FieldType::Bytes, false, true) => Some("json::bytes_opt"),
        (FieldType::Bytes, false, false) => Some("json::bytes"),
        (FieldType::Timestamp, true, _) => Some("json::timestamp_list"),
        (FieldType::Timestamp, false, _) => Some("json::timestamp"),
        _ => None,
    }
}

fn contracts_cargo(project: &Project) -> String {
    let mut cargo = CONTRACTS_CARGO.to_string();
    if json_adapters(project) {
        cargo = cargo.replace(
            "serde.workspace = true\n",
            "serde.workspace = true\nbase64.workspace = true\nchrono.workspace = true\n",
        );
        // The unit tests of the adapters read JSON.
        cargo = cargo.replace(
            "[build-dependencies]",
            "[dev-dependencies]\nserde_json.workspace = true\n\n[build-dependencies]",
        );
    }
    if json_raw(project) {
        cargo = cargo.replace(
            "serde.workspace = true\n",
            "serde.workspace = true\nserde_json.workspace = true\n",
        );
    }
    cargo
}

fn root_cargo(project: &Project) -> String {
    let mut members = vec!["\"contracts\"".to_string(), "\"runtime\"".to_string()];
    members.extend(
        project
            .services
            .iter()
            .map(|s| format!("\"{}\"", service::dir(s))),
    );
    format!(
        r#"# @generated by service-builder. Do not edit: changes are overwritten on export.
[workspace]
resolver = "3"
members = [{}]

[workspace.package]
version = "0.1.0"
edition = "2024"

[workspace.dependencies]
anyhow = "1"
prost = "0.14"
prost-types = "0.14"
serde = {{ version = "1", features = ["derive"] }}
axum = {{ version = "0.8", default-features = false, features = ["http1", "json", "query", "tokio"] }}
tower-http = {{ version = "0.6", default-features = false, features = ["cors"] }}
protox = "0.10"
# `curl` works around librdkafka 2.12 including <curl/curl.h> even when curl is disabled.
rdkafka = {{ version = "0.39", features = ["cmake-build", "tokio", "curl"] }}
# `native-tls` reuses the OpenSSL that rdkafka already needs.
sqlx = {{ version = "0.8", default-features = false, features = ["runtime-tokio", "tls-native-tls", "postgres"] }}
tokio = {{ version = "1", features = ["macros", "rt-multi-thread", "signal", "sync", "time"] }}
tonic = "0.14"
tonic-prost = "0.14"
tonic-prost-build = "0.14"
tracing = "0.1"
tracing-subscriber = {{ version = "0.3", features = ["env-filter"] }}
uuid = {{ version = "1", features = ["v4", "v7"] }}
aes-gcm = "0.10"
base64 = "0.22"
ed25519-dalek = "2.1"
jsonwebtoken = {{ version = "11", default-features = false, features = ["rust_crypto"] }}
serde_json = "1"
argon2 = "0.6"
sha2 = "0.11"
rand = "0.10"
hex = "0.4"
hmac = "0.13"
sha1 = "0.11"
zxcvbn = "3"
ammonia = "4"
sqids = "0.4"
regex = "1"
jiff = {{ version = "0.2", default-features = false, features = ["std", "tzdb-bundle-always"] }}
aws-config = "1"
aws-sdk-s3 = "1"
png = "0.18"
flate2 = "1"
calamine = "0.41"
# The version calamine reads the archive with: the two share one build.
zip = {{ version = "9", default-features = false, features = ["deflate"] }}
async-trait = "0.1"
chrono = "0.4"
dotenvy = "0.15"
futures = "0.3"
hickory-resolver = "0.25"
lettre = {{ version = "0.11", default-features = false, features = ["builder"] }}
mail-auth = "0.7"
native-tls = "0.2"
prometheus = {{ version = "0.14", features = ["process"] }}
rsa = {{ version = "0.9", features = ["pem"] }}
rustls-pki-types = "1"
rustls = {{ version = "0.23", default-features = false, features = ["ring", "std"] }}
subtle = "2"
tera = "1"
tokio-native-tls = "0.3"
tower = {{ version = "0.5", features = ["util"] }}
redis = {{ version = "1.7", features = ["tokio-comp", "connection-manager"] }}
reqwest = {{ version = "0.13", default-features = false, features = ["json", "native-tls"] }}
rlimit = "0.10"
bytes = "1"
httparse = "1"
thiserror = "2"
{graphql}webauthn-rs = {{ version = "0.5", features = ["danger-allow-state-serialisation", "conditional-ui"] }}
webauthn-authenticator-rs = {{ version = "0.5", default-features = false, features = ["softtoken"] }}
"#,
        members.join(", "),
        graphql = if serves_graphql(project) {
            "async-graphql = { version = \"7\", default-features = false, features = [\"dynamic-schema\"] }\n"
        } else {
            ""
        }
    )
}

const CONTRACTS_CARGO: &str = r#"# @generated by service-builder. Do not edit: changes are overwritten on export.
[package]
name = "contracts"
version.workspace = true
edition.workspace = true

[dependencies]
prost.workspace = true
prost-types.workspace = true
serde.workspace = true
tonic.workspace = true
tonic-prost.workspace = true

[build-dependencies]
protox.workspace = true
tonic-prost-build.workspace = true
"#;

/// Compiles the proto with `protox` (pure Rust), so no `protoc` is needed on the machine.
/// API schemas also derive serde: they travel as JSON on the HTTP routes.
fn contracts_build(project: &Project, proto_name: &str) -> String {
    let package = proto::package_name(project);
    let mut c = Code::new();
    c.line("// @generated by service-builder. Do not edit: changes are overwritten on export.");
    c.open("fn main() -> Result<(), Box<dyn std::error::Error>>");
    c.line(format!(
        "let descriptors = protox::compile([\"{proto_name}\"], [\"proto\"])?;"
    ));
    // The API schemas travel as JSON, and so do the events a mail service renders its mails from.
    let api = json_messages(project);
    // A dictionary is a sorted map: its JSON does not change from one answer to the next.
    let maps = if has_maps(project) {
        ".btree_map(\".\")"
    } else {
        ""
    };
    if api.is_empty() {
        c.line(format!(
            "tonic_prost_build::configure(){maps}.compile_fds(descriptors)?;"
        ));
    } else {
        c.line(format!(
            "let mut builder = tonic_prost_build::configure(){maps};"
        ));
        c.line("// Missing JSON fields take their default, like protobuf fields do.");
        let names: Vec<String> = api.iter().map(|m| format!("{:?}", m.name)).collect();
        c.open(format!("for message in [{}]", names.join(", ")));
        c.line(format!("let path = format!(\".{package}.{{message}}\");"));
        c.line("builder = builder");
        c.line("    .type_attribute(&path, \"#[derive(serde::Serialize, serde::Deserialize)]\")");
        c.line("    .type_attribute(&path, \"#[serde(default)]\");");
        c.close();
        // `bytes` and `timestamp` have no JSON form of their own: base64 and RFC 3339 (see `contracts::json`).
        for m in &api {
            for f in &m.fields {
                if let Some(json) = &f.json_name {
                    c.line(format!(
                        "builder = builder.field_attribute(\".{package}.{}.{}\", \"#[serde(rename = \\\"{json}\\\")]\");",
                        m.name, f.name
                    ));
                }
                if let Some(adapter) = json_adapter(f) {
                    c.line(format!(
                        "builder = builder.field_attribute(\".{package}.{}.{}\", \"#[serde(with = \\\"crate::{adapter}\\\")]\");",
                        m.name, f.name
                    ));
                }
            }
        }
        c.line("builder.compile_fds(descriptors)?;");
    }
    c.line("println!(\"cargo:rerun-if-changed=proto\");");
    c.line("Ok(())");
    c.close();
    c.finish()
}

fn contracts_lib(project: &Project) -> String {
    let mut c = Code::new();
    c.line("// @generated by service-builder. Do not edit: changes are overwritten on export.");
    c.line("//! Messages and gRPC stubs generated from the project schemas, plus topic names.");
    c.blank();
    if json_adapters(project) {
        c.line("pub mod json;");
    }
    if json_raw(project) {
        c.line("pub mod json_raw;");
    }
    if json_adapters(project) || json_raw(project) {
        c.blank();
    }
    c.open("pub mod pb");
    c.line(format!(
        "tonic::include_proto!(\"{}\");",
        proto::package_name(project)
    ));
    c.close();
    c.blank();
    c.line("/// Kafka topic names.");
    c.open("pub mod topics");
    for t in &project.topics {
        let producers = if t.producers.is_empty() {
            String::new()
        } else {
            format!(" Produced by {}.", t.producers.join(", "))
        };
        c.line(format!(
            "/// Carries `pb::{}`.{producers}\npub const {}: &str = {:?};",
            t.message,
            topic_const(&t.name),
            t.name
        ));
        c.line(format!(
            "/// Where records of `{}` that could not be handled or published are parked.\npub const {}_DLQ: &str = \"{}.dlq\";",
            t.name,
            topic_const(&t.name),
            t.name
        ));
    }
    c.close();
    c.finish()
}

pub(crate) fn docker_compose(project: &Project) -> String {
    let mut compose = "# @generated by service-builder. Do not edit: changes are overwritten on export.\n\
     # Local infrastructure: Kafka (KRaft, no ZooKeeper) on localhost:9092 and PostgreSQL on localhost:5432.\n\
     # Each service creates its own database on start-up. The ports are on the loopback only: no password protects them.\n\
     services:\n\
     \x20 kafka:\n\
     \x20   image: apache/kafka:3.9.0\n\
     \x20   ports:\n\
     \x20     - \"127.0.0.1:9092:9092\"\n\
     \x20 postgres:\n\
     \x20   image: postgres:16\n\
     \x20   environment:\n\
     \x20     POSTGRES_PASSWORD: postgres\n\
     \x20   ports:\n\
     \x20     - \"127.0.0.1:5432:5432\"\n\
     \x20   volumes:\n\
     \x20     - postgres-data:/var/lib/postgresql/data\n\
     volumes:\n\
     \x20 postgres-data:\n"
        .to_string();
    // A mail service delivers to a relay in development: Mailpit catches what it sends (web interface on :8025).
    if project
        .services
        .iter()
        .any(|s| s.kind == sb_model::ServiceKind::Mta)
    {
        compose = compose.replacen(
            "\nvolumes:\n",
            "\n\x20 mailpit:\n\
             \x20   image: axllent/mailpit\n\
             \x20   ports:\n\
             \x20     - \"127.0.0.1:1025:1025\"\n\
             \x20     - \"127.0.0.1:8025:8025\"\n\
             volumes:\n",
            1,
        );
    }
    // A real-time service reads the channel its events come on, and the traces of the sessions, from DragonflyDB (any server
    // that speaks the Redis protocol would do: Valkey, Redis).
    if project.uses_store() {
        compose = compose.replacen(
            "\nvolumes:\n",
            "\n\x20 dragonfly:\n\
             \x20   image: docker.dragonflydb.io/dragonflydb/dragonfly\n\
             \x20   ulimits:\n\
             \x20     memlock: -1\n\
             \x20   ports:\n\
             \x20     - \"127.0.0.1:6379:6379\"\n\
             volumes:\n",
            1,
        );
    }
    // The search steps ask Meilisearch (on :7700). No key in development: give it one in production.
    if project.uses_search() {
        compose = compose.replacen(
            "\nvolumes:\n",
            "\n\x20 meilisearch:\n\
             \x20   image: getmeili/meilisearch:v1.12\n\
             \x20   environment:\n\
             \x20     MEILI_ENV: development\n\
             \x20     MEILI_NO_ANALYTICS: \"true\"\n\
             \x20   ports:\n\
             \x20     - \"127.0.0.1:7700:7700\"\n\
             \x20   volumes:\n\
             \x20     - meili-data:/meili_data\n\
             volumes:\n\
             \x20 meili-data:\n",
            1,
        );
    }
    compose
}

fn readme(project: &Project) -> String {
    let mut s = format!(
        "# {}\n\nGenerated by Service Builder. Event-driven Rust services: gRPC for RPC, Kafka for events.\n\n\
         ## Run\n\n```sh\ndocker compose up -d      # Kafka on localhost:9092, PostgreSQL on localhost:5432\n",
        project.name
    );
    for svc in &project.services {
        s.push_str(&format!("cargo run -p {}\n", service::crate_name(svc)));
    }
    s.push_str(
        "```\n\nEach service runs in its own terminal. Topics are created on startup.\n\n\
         Build requirements: a C/C++ toolchain, `cmake`, `pkg-config` and OpenSSL headers \
         (Debian/Ubuntu: `sudo apt install build-essential cmake pkg-config libssl-dev`). \
         `protoc` is not needed.\n\n",
    );
    s.push_str("## Services\n\n");
    for svc in &project.services {
        s.push_str(&service_doc(project, svc));
    }
    s.push_str(
        "\n## Notes\n\n\
         - Events are protobuf messages (see `contracts/proto`). Field numbers are stable across regenerations.\n\
         - Consumers are at-least-once: make handlers idempotent. While the database or the network is away, an event waits and its \
         partition with it; one that is refused, or keeps failing, is parked on `<topic>.dlq`. `<service> dlq list`, `show`, \
         `replay` and `discard` (the binary of the service that consumes it, with `KAFKA_BROKERS`) deal with those.\n\
         - Every service owns a PostgreSQL database (created on start-up). A flow runs in one transaction, `tx`, opened by its first step that needs it: the events it \
         publishes are written to the service's `outbox` table in that transaction, then relayed to Kafka (woken right after the commit). \
         An event that still cannot be published after `OUTBOX_MAX_ATTEMPTS` attempts is parked on `<topic>.dlq` and kept in the table \
         with `dead_at` set. Delivery is at-least-once.\n\
         - In a *Code Rust* step use `tx` for your own queries, and call `tx.commit().await?` before an early `return`: \
         otherwise the transaction, and the events queued in it, are rolled back. After a commit of your own that queued events, \
         `eda_runtime::outbox::wake()` publishes them at once (without it, some tens of milliseconds later).\n\
         - HTTP routes (for the front) speak JSON with the field names of the API schema. `{param}` of the path fills the field of the same \
         name; the other fields come from the JSON body (POST, PUT, PATCH) or the query string (GET, DELETE). Errors are `{ \"error\": \"...\" }`: \
         a flow picks the status with `return Err(eda_runtime::http::HttpError::not_found(\"...\").into());`, a write the database \
         refuses is a 409 (`DEJA_UTILISE` for a value already used, `REFERENCE_EN_CONFLIT` for a foreign key), any other error is a 500 \
         whose details only go to the logs. Browsers may call the API from the origins of `CORS_ORIGINS` (`*` by default, set it in production).\n\
         - Environment: `KAFKA_BROKERS`, `<SERVICE>_PORT` (gRPC), `<SERVICE>_HTTP_PORT`, `CORS_ORIGINS`, `<SERVICE>_URL` (address used to call \
         another service), `<SERVICE>_DATABASE_URL` (with `APP_ENV=production` a service does not start while its database, Kafka or a \
         service it calls has no address; anywhere else the default is on `localhost`), `DATABASE_MAX_CONNECTIONS` (the connections of the pool of an instance, 10 by default; \
         PostgreSQL accepts 100 in all unless told otherwise), `DATABASE_READ_RESERVED_CONNECTIONS` (those of them that the handlers \
         that write leave to the ones that only read, so that a slow commit does not hold the reads: a quarter by default, 0 for none; a handler that writes on some paths only \
         counts as a read until it writes), `DATABASE_ACQUIRE_TIMEOUT_MS` (how long a handler waits for a connection of the pool before it answers 503: 5000 by default), \
         `OUTBOX_MAX_ATTEMPTS`, and `DRAGONFLY_URL` for a service that pushes events to the browsers, counts a shared rate limit \
         or keeps a cache (a `publishLive` step and the cache writes: sent right after the commit, best effort), and the key a service signs its proof-of-work challenges with \
         (`CHALLENGE_HMAC_KEY` by default, the same on every replica, required in production). `LIMIT_WAIT_MS` (10000) is how long a step with \
         `maxConcurrent` waits for a place before it answers a 503, `LIMIT_MAX_WAITING` (32 per place) how many wait at most in a group, the next one \
         getting its 503 at once, `JWKS_PUBLISH_EVERY_SECS` (300) how often a service publishes its keys again.\n\
         - A step with a `metric` name is measured, when the project has a metrics exporter: `sb_step_runs_total{service, step, outcome}` \
         (`ok`: the flow went on; `stopped`: the step ended it) and the histogram `sb_step_duration_seconds{service, step}`. In such a service, \
         `<handler>__tx_begin` (the wait for a place to write and for a connection of the pool, and `BEGIN`) and `<handler>__tx_commit` are measured too (not a `commit` \
         written in a *Code Rust* step). Prometheus scrapes \
         `GET /metrics` on `METRICS_PORT` (9464 for the first service, 9465 for the second...), with `Authorization: Bearer $METRICS_TOKEN` \
         (or `METRICS_ALLOW_OPEN=true`); OTLP is pushed as HTTP/JSON to `OTEL_EXPORTER_OTLP_ENDPOINT` (`http://localhost:4318`) every \
         `OTEL_METRIC_EXPORT_INTERVAL` ms (60000), with `OTEL_EXPORTER_OTLP_HEADERS` (each instance names itself with `service.instance.id`, so that replicas do not overwrite each other; `OTEL_SERVICE_NAME` and `OTEL_RESOURCE_ATTRIBUTES` are read as the OpenTelemetry SDKs do); Loki gets one line per run on `LOKI_URL` \
         (`LOKI_TENANT`, `LOKI_AUTH`, `LOKI_PUSH_EVERY_MS`), with the `trace_id` of the request.\n\
         - Every request has a trace (`eda_runtime::trace`, W3C `traceparent`): read from the header of an HTTP or gRPC request or of a \
         Kafka record, or started there; written as `trace_id` on every log line of the request and in the `traceparent` header of the \
         answer; sent on with the `httpCall` steps and the events of the outbox. A task spawned for a request must be handed the span \
         (`eda_runtime::trace::spawn`, or `.in_current_span()`), or it loses the trace.\n\
         - A route marked internal is for the other services: it answers 404 to a request that came through a proxy (`Forwarded`, \
         `X-Forwarded-For` or `X-Forwarded-Host`), and neither the proxy of the stack nor the OpenAPI document knows it.\n\
         - Everything here is regenerated on export: edit the project in Service Builder, not these files.\n",
    );
    s
}

/// What the operator of a mail service has to set: nothing of it is in the project, the secrets least of all.
fn mta_doc(svc: &Service) -> String {
    let db = format!("{}_DATABASE_URL", sb_model::names::shouty(&svc.name));
    let mut s = format!(
        "### {} (mail service, HTTP port {})\n\n\
         A ready-made mail transfer agent: it turns the events below into mails, queues them in its own database \
         (`mail_queue`), signs them with DKIM and delivers them over SMTP, retrying with a growing delay, and receives \
         the bounces. `/health`, `/livez`, `/readyz` and `/metrics` are on the HTTP port.\n\n",
        svc.name,
        svc.http_port.unwrap_or_default()
    );
    for c in &svc.consumers {
        s.push_str(&format!("- mails `{}`\n", c.topic));
    }
    let rules = || svc.consumers.iter().filter_map(|c| c.mail.as_ref());
    if rules().any(|r| r.mailbox.is_some()) {
        s.push_str("\n### User mailboxes\n\nSet `MAILBOX_KEY` (encrypts the passwords) and `MAILBOX_API_TOKEN`, 32 characters at least each. The application defines a mailbox with `PUT /mailboxes/{key}` (`Authorization: Bearer <token>`, body `{\"email\", \"name\", \"host\", \"port\", \"security\": \"starttls\"|\"tls\", \"username\", \"password\"}`; `GET`, `DELETE`, `GET /mailboxes`). A flow of the project calls it with an `httpCall` whose `service` is this one: `http://` is then accepted with the token, on the internal network only. Keep these routes off the public network. In development, `MAILBOX_ALLOW_INSECURE=true` allows `security: none`, any port and any host (Mailpit). Without it the host must be on the public internet: a private address is a 400, and a name that resolves to one (private, loopback, link-local, CGNAT, metadata) fails for good with `HOTE_INJOIGNABLE`, without a connection.\n\n`POST /mailboxes/{key}/test` with `{\"to\"}` sends a short mail from the mailbox at once and answers a 200 `{\"code\"}` within 10 seconds (give the call a longer timeout): `OK`, `AUTH_REFUSEE`, `HOTE_INJOIGNABLE`, `TLS_INVALIDE`, `EXPEDITEUR_REFUSE`, `DESTINATAIRE_REFUSE`, `MESSAGE_REFUSE`, `REFUS_TEMPORAIRE` or `ERREUR_INTERNE`; a 404 when the key has no mailbox.\n");
        if let Some(topic) = &svc.mail_failure_topic {
            s.push_str(&format!("\nA mail of a mailbox that fails for good is told on `{topic}`, with the key of the mailbox and the same codes (and `BOITE_INCONNUE`): at once when the server refuses it (5xx) or an address of the event is malformed, after the last attempt otherwise.\n"));
        }
    }
    if rules().any(|r| !r.tags.is_empty()) {
        s.push_str("\n### Tags\n\n`MAIL_TAGS_FORMAT` picks the headers of the sending platform: `header` (default), `ses`, `mailgun`, `postmark`, `sendgrid`, `brevo`.\n");
    }
    if !svc.senders.is_empty() {
        s.push_str("\n### Senders\n\nA mail rule with `sender` leaves from that address and is signed with its own DKIM key; the sender is fixed by the event's rule, never by the payload. A rule naming a sender that is not loaded fails for good (no fallback to `SMTP_FROM_EMAIL`).\n\n");
        for sd in &svc.senders {
            let var = format!("SENDER_{}_DKIM_PRIVATE_KEY", sd.id.to_uppercase());
            s.push_str(&format!(
                "- `{id}` — `{email}`. Key: `{var}_PATH` or `{var}_PEM` (required at start-up). DNS of `{domain}`: \
                 DKIM TXT `{sel}._domainkey.{domain}` (public key), SPF TXT allowing the IP that sends (`v=spf1 ip4:<ip> -all`), \
                 DMARC TXT `_dmarc.{domain}` (`v=DMARC1; p=none; rua=mailto:<address>`, then tighten). The envelope sender stays \
                 `SMTP_FROM_EMAIL` so bounces come back to this service; DMARC passes on the DKIM alignment.\n",
                id = sd.id,
                email = sd.email,
                domain = sd.dkim_domain,
                sel = sd.dkim_selector,
            ));
        }
        s.push('\n');
    }
    s.push_str(&format!(
        "\nThe mails are templates ([Tera](https://keats.github.io/tera/)) rendered with the fields of the event; they are \
         copied into the `mail_templates` table at start-up if they are not there yet, and **editable there** afterwards \
         without a restart. The recipient's name in `To` comes from the event's `firstname` and `name`, or `clientName`.\n\n\
         Environment (required): `SMTP_FROM_EMAIL`, `SMTP_FROM_NAME`, `DKIM_SELECTOR`, `DKIM_DOMAIN` and the key, \
         `DKIM_PRIVATE_KEY_PATH` or `DKIM_PRIVATE_KEY_PEM` (RSA, PKCS#1 or PKCS#8: `openssl genrsa -out dkim.pem 2048`); \
         publish the public key in DNS as `<DKIM_SELECTOR>._domainkey.<DKIM_DOMAIN>`.\n\
         Optional: `SMTP_HOST` and `SMTP_PORT` (a relay; without them each mail goes straight to the MX of its recipient, \
         which must be on the public internet: a mail server of the private network is reached through a relay; in \
         development `SMTP_HOST=localhost SMTP_PORT=1025` delivers to Mailpit, whose interface is on \
         http://localhost:8025), `BOUNCE_LISTEN_PORT` (2525) and `BOUNCE_HOSTNAME` for the inbound SMTP server that receives \
         bounces, `MAIL_RETENTION_DAYS` (30, from 8 to 3650: how long a mail that was given up on, and a bounce, stay in the \
         database; it must be longer than the retention of the topics, or an event Kafka delivers again is mailed again), \
         `WORKER_BATCH_SIZE` (500), `WORKER_CONCURRENCY` (50), `SERVER_PORT`, `{db}`, `METRICS_TOKEN` (or \
         `METRICS_ALLOW_OPEN=true`).\n\n"
    ));
    s
}

/// What the operator of a real-time service has to set: the project holds the five names, the environment the rest.
fn realtime_doc(svc: &Service) -> String {
    let config = svc.realtime.clone().unwrap_or_default();
    format!(
        "### {} (real-time service, HTTP port {})\n\n\
         Pushes events to browsers over SSE. `GET {}` opens a stream, authenticated by the access token in the cookie `{}` \
         (EdDSA, issuer `{}`, claims `sub`, `sid`, `exp`, and optionally `tid` and `permissions`). The API publishes each event as JSON on the \
         channel `{}` of DragonflyDB (or Valkey, or Redis): `{{\"type\": \"contact.updated\", \"tenantId\": \"...\", \"permission\": \
         \"contacts.view\", \"data\": {{\"id\": \"...\"}}}}`; it reaches the streams whose rights hold the permission, \
         `accountIds` without it, or every stream of `accountId`. `tenantId` is optional: a system with no companies leaves it out of the \
         tokens (`tid`) and of the events, and everything happens in one scope; a scope never leaks into another. A stream lives while its session does: the API \
         leaves `{}:<session id>` = `{{\"accountId\", \"tenantId\" (optional), \"exp\"}}` with each token it issues, and says so on the channel (`session.traced`): a session that changed company \
         loses the streams it had in the old one at once, and the browser opens another with its new token. A revoked session (`{{\"revoked\": true}}` in place of the trace, `session.untraced` on the channel) \
         loses its streams at once and gets a 401 if it asks for another. `/livez`, `/readyz` and \
         `/metrics` are on the HTTP port.\n\n\
         Built for tens of thousands of streams on one instance: an event is looked up by account and by (company, permission) and \
         handed to its recipients only, a stream holds no task and no timer, and its memory is bounded by `REALTIME_MAX_CONNECTIONS`. \
         `cargo run --release -p {} --example load` measures it on your hardware.\n\n\
         Environment: `DRAGONFLY_URL` and `JWKS_URL` (required in production), `CORS_ALLOWED_ORIGINS` (the origins of the front, \
         required in production, never `*`), `SERVER_PORT`, `SERVER_HOST`, `REALTIME_MAX_CONNECTIONS` (60000: beyond it a stream is \
         refused with a 503 and the memory stays bounded; size the container for it), `REALTIME_MAX_PER_ACCOUNT` (20: the oldest \
         stream of the account is closed), `REALTIME_QUEUE` (256 frames before a stream that does not read is closed), \
         `REALTIME_RESYNC_SPREAD_SECS` (10: after the channel was lost the open streams are told, over that time, to read their \
         state again), `REALTIME_RENEW_GRACE_SECS` (120), `METRICS_TOKEN` (or `METRICS_ALLOW_OPEN=true`). The limit of open files \
         (`ulimit -n`) is raised at start-up as far as the system allows.\n\n",
        svc.name,
        svc.http_port.unwrap_or_default(),
        config.path,
        config.access_cookie,
        config.issuer,
        config.channel,
        config.session_key_prefix,
        service::crate_name(svc),
    )
}

fn service_doc(project: &Project, svc: &Service) -> String {
    if svc.kind == sb_model::ServiceKind::Mta {
        return mta_doc(svc);
    }
    if svc.kind == sb_model::ServiceKind::Realtime {
        return realtime_doc(svc);
    }
    let mut s = format!("### {} (gRPC port {})\n\n", svc.name, svc.port);
    if let Some(port) = svc.http_port.filter(|_| !svc.routes.is_empty()) {
        s.push_str(&format!("HTTP API on port {port}:\n\n"));
    }
    for r in &svc.routes {
        s.push_str(&format!(
            "- `{} {}` -> `{}` ({}, {}){}\n",
            r.method.as_str(),
            r.path,
            r.name,
            r.request,
            r.response,
            if r.internal {
                ", internal: for the other services only"
            } else {
                ""
            }
        ));
    }
    for r in &svc.rpcs {
        s.push_str(&format!(
            "- RPC `{}({}) -> {}`\n",
            r.name, r.request, r.response
        ));
    }
    for c in &svc.consumers {
        s.push_str(&format!("- consumes `{}` with `{}`\n", c.topic, c.name));
    }
    if let Some(publish) = &svc.jwks_publish {
        s.push_str(&format!(
            "- publishes the public keys of its tokens (a JWKS) on `{}`, at start-up and every `JWKS_PUBLISH_EVERY_SECS`\n",
            publish.topic
        ));
    }
    for topic in svc.jwks_topics() {
        s.push_str(&format!(
            "- reads the keys that check its tokens from `{topic}` (from the start of the topic, kept in memory)\n"
        ));
    }
    for t in project
        .topics
        .iter()
        .filter(|t| t.producers.contains(&svc.name))
    {
        s.push_str(&format!("- produces `{}`\n", t.name));
    }
    s.push('\n');
    s
}
