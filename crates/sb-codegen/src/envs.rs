//! The environment variables each generated service reads, so that the stack hands each one its own and nothing else: the
//! key that signs the tokens is not in the environment of the service that sends the mails.
//!
//! Three sources: what the code of its kind and of its runtime features reads (the lists below, checked against the
//! templates by a test), the names its steps give (`keyEnv`, `secretEnv`, `baseUrlEnv`...), and the names the Rust of the
//! project reads itself (`std::env::var("NAME")`).

use std::collections::BTreeSet;

use sb_model::names::shouty;
use sb_model::{MetricsExporter, Project, Service, ServiceKind};
use serde_json::Value;

/// The environment file of the project, as far as the stack needs to know it: never its values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnvFile {
    /// The variables it sets to something.
    pub names: Vec<String>,
    /// The files of the host a variable names by an absolute path (`DKIM_PRIVATE_KEY_PATH=/…/dkim.pem`), with that variable.
    pub files: Vec<(String, String)>,
}

const ANY: &[&str] = &["APP_ENV", "RUST_LOG", "RUST_BACKTRACE"];
/// Read by libraries (the proxies, the certificates, the time zone): given when the environment file sets them.
const LIBRARIES: &[&str] = &[
    "ALL_PROXY",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "TZ",
];
/// What a service that runs on the runtime reads, whatever its features.
const RUNTIME: &[&str] = &[
    "KAFKA_BROKERS",
    "OUTBOX_MAX_ATTEMPTS",
    "DATABASE_MAX_CONNECTIONS",
    "DATABASE_READ_RESERVED_CONNECTIONS",
    "DATABASE_ACQUIRE_TIMEOUT_MS",
    "LIMIT_WAIT_MS",
    "LIMIT_MAX_WAITING",
    "JWKS_PUBLISH_EVERY_SECS",
];
const PASSKEYS: &[&str] = &[
    "APP_URL",
    "APP_NAME",
    "WEBAUTHN_RP_ID",
    "WEBAUTHN_ALLOWED_ORIGINS",
];
const OBJECTS: &[&str] = &[
    "S3_ENDPOINT",
    "S3_PUBLIC_ENDPOINT",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
];
const GRAPHQL: &[&str] = &[
    "GRAPHQL_INTROSPECTION",
    "GRAPHQL_MAX_DEPTH",
    "GRAPHQL_MAX_COMPLEXITY",
];
const METRICS: &[&str] = &["METRICS_PORT", "METRICS_TOKEN", "METRICS_ALLOW_OPEN"];
/// What a service that has a search step reads: where Meilisearch is, its key, and what is put before the names of its indexes.
const SEARCH: &[&str] = &[
    "MEILI_URL",
    "MEILI_MASTER_KEY",
    "MEILI_API_KEY",
    "MEILI_INDEX_PREFIX",
];
const OTLP: &[&str] = &[
    "OTEL_EXPORTER_OTLP_METRICS_ENDPOINT",
    "OTEL_EXPORTER_OTLP_ENDPOINT",
    "OTEL_EXPORTER_OTLP_HEADERS",
    "OTEL_METRIC_EXPORT_INTERVAL",
    "OTEL_SERVICE_NAME",
    "OTEL_RESOURCE_ATTRIBUTES",
];
const LOKI: &[&str] = &["LOKI_URL", "LOKI_TENANT", "LOKI_AUTH", "LOKI_PUSH_EVERY_MS"];
const MTA: &[&str] = &[
    "BOUNCE_HOSTNAME",
    "BOUNCE_LISTEN_PORT",
    "DKIM_DOMAIN",
    "DKIM_PRIVATE_KEY_PATH",
    "DKIM_PRIVATE_KEY_PEM",
    "DKIM_SELECTOR",
    "MAILBOX_ALLOW_INSECURE",
    "MAILBOX_API_TOKEN",
    "MAILBOX_KEY",
    "MAIL_RETENTION_DAYS",
    "MAIL_TAGS_FORMAT",
    "SERVER_PORT",
    "SMTP_FROM_EMAIL",
    "SMTP_FROM_NAME",
    "SMTP_HOST",
    "SMTP_PORT",
    "WORKER_BATCH_SIZE",
    "WORKER_CONCURRENCY",
];
const REALTIME: &[&str] = &[
    "CORS_ALLOWED_ORIGINS",
    "DRAGONFLY_URL",
    "JWKS_URL",
    "REALTIME_MAX_CONNECTIONS",
    "REALTIME_MAX_PER_ACCOUNT",
    "REALTIME_QUEUE",
    "REALTIME_RENEW_GRACE_SECS",
    "REALTIME_RESYNC_SPREAD_SECS",
    "SERVER_HOST",
    "SERVER_PORT",
];

/// The variables `service` reads. `file`: the environment file, for the names only it can tell (see [`LIBRARIES`]).
/// The project comes with its fragments in place.
pub fn read_by(project: &Project, service: &Service, file: &EnvFile) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut add = |list: &[&str]| names.extend(list.iter().map(|n| n.to_string()));
    add(ANY);
    let own = |suffix: &str| format!("{}_{suffix}", shouty(&service.name));
    match service.kind {
        ServiceKind::Standard => {
            add(RUNTIME);
            add(&["CORS_ORIGINS"]);
            add(&[&own("PORT"), &own("HTTP_PORT"), &own("DATABASE_URL")]);
            for other in project.services.iter().filter(|s| s.name != service.name) {
                add(&[&format!("{}_URL", shouty(&other.name))]);
            }
            if crate::service::uses_passkeys(service) {
                add(PASSKEYS);
            }
            if !service.bucket_envs().is_empty() {
                add(OBJECTS);
            }
            if crate::graphql::serves_endpoint(service) {
                add(GRAPHQL);
            }
            if service.uses_password_strength() {
                add(&["PWNED_PASSWORDS_URL"]);
            }
            if service.uses_key_value() || crate::service::uses_live(service) {
                add(&["DRAGONFLY_URL"]);
            }
            if service.uses_search() {
                add(SEARCH);
            }
            if let Some(challenge) = &service.challenge {
                add(&[&challenge.key_env]);
            }
            if crate::service::exports_metrics(project, service) {
                add(METRICS);
                for exporter in &project.metrics.exporters {
                    match exporter {
                        MetricsExporter::Otlp => add(OTLP),
                        MetricsExporter::Loki => add(LOKI),
                        _ => {}
                    }
                }
            }
        }
        ServiceKind::Mta => {
            add(RUNTIME);
            add(MTA);
            add(METRICS);
            add(&[&own("DATABASE_URL")]);
            for sender in &service.senders {
                let key = format!("SENDER_{}_DKIM_PRIVATE_KEY", sender.id.to_uppercase());
                add(&[&format!("{key}_PATH"), &format!("{key}_PEM")]);
            }
        }
        ServiceKind::Realtime => {
            add(REALTIME);
            add(METRICS);
        }
    }
    let mut texts = vec![];
    if let Ok(json) = serde_json::to_value(service) {
        named(&json, &mut names, &mut texts);
    }
    for text in &texts {
        names.extend(read_in_rust(text));
    }
    // A name the project's own Rust holds in another way (a helper, a constant), when the environment file has it.
    for name in &file.names {
        if LIBRARIES.contains(&name.as_str())
            || texts.iter().any(|t| t.contains(&format!("\"{name}\"")))
        {
            names.insert(name.clone());
        }
    }
    names
}

/// The names under the keys that end with `Env` or `Envs`, and every text that holds a quote (Rust, maybe).
fn named(json: &Value, names: &mut BTreeSet<String>, texts: &mut Vec<String>) {
    match json {
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::String(name) if key.ends_with("Env") => {
                        names.extend(is_name(name).then(|| name.clone()));
                    }
                    Value::Array(list) if key.ends_with("Envs") => names.extend(
                        list.iter()
                            .filter_map(Value::as_str)
                            .filter(|n| is_name(n))
                            .map(str::to_string),
                    ),
                    _ => named(value, names, texts),
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| named(v, names, texts)),
        Value::String(text) if text.contains('"') => texts.push(text.clone()),
        _ => {}
    }
}

/// An environment variable name, as the editor accepts them: nothing else reaches the compose file.
fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// The names a piece of Rust reads from the environment.
fn read_in_rust(code: &str) -> Vec<String> {
    ["var(\"", "var_os(\"", "env_or(\"", "from_env(\""]
        .iter()
        .flat_map(|call| code.split(call).skip(1))
        .filter_map(|rest| rest.split_once('"'))
        .filter(|(name, _)| is_name(name))
        .map(|(name, _)| name.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_model::sample;

    /// The names a source reads, its tests apart, through the helpers of the templates too.
    fn read_by_source(source: &str) -> BTreeSet<String> {
        let code = source.split("#[cfg(test)]\nmod ").next().unwrap();
        [
            "env_non_empty(\"",
            "required(\"",
            "number(\"",
            "env_ms(\"",
            "optional(\"",
        ]
        .iter()
        .flat_map(|call| code.split(call).skip(1))
        .filter_map(|rest| rest.split_once('"'))
        .map(|(name, _)| name.to_string())
        .filter(|name| is_name(name))
        .chain(read_in_rust(code))
        .collect()
    }

    #[test]
    fn every_variable_the_generated_code_reads_is_handed_over() {
        let mut p = sample::showcase();
        p.metrics.exporters = vec![
            MetricsExporter::Prometheus,
            MetricsExporter::Otlp,
            MetricsExporter::Loki,
        ];
        let files = crate::generate(&p).unwrap();
        let p = p.with_fragments();
        for service in &p.services {
            let names = read_by(&p, service, &EnvFile::default());
            let dir = format!("services/{}/src/", crate::service::crate_name(service));
            let mut read = BTreeSet::new();
            for f in files.iter().filter(|f| f.path.starts_with(&dir)) {
                read.extend(read_by_source(&f.content));
            }
            assert!(!read.is_empty(), "{dir}");
            let missing: Vec<_> = read.difference(&names).collect();
            assert!(missing.is_empty(), "{}: {missing:?}", service.name);
        }
        // The runtime: each variable is in one of the lists.
        let known: BTreeSet<&str> = [
            ANY, RUNTIME, PASSKEYS, OBJECTS, GRAPHQL, METRICS, OTLP, LOKI, SEARCH,
        ]
        .concat()
        .into_iter()
        .chain(["PWNED_PASSWORDS_URL", "DRAGONFLY_URL"])
        .collect();
        for f in files.iter().filter(|f| f.path.starts_with("runtime/src/")) {
            for name in read_by_source(&f.content) {
                assert!(
                    known.contains(name.as_str()) || name.contains("TEST_"),
                    "{}: {name}",
                    f.path
                );
            }
        }
    }

    #[test]
    fn a_service_gets_the_names_its_steps_and_its_rust_give_and_not_those_of_the_others() {
        let mut p = sample::orders();
        sample::add_jwt(&mut p);
        let file = EnvFile {
            names: ["JWT_SIGNING_KEY", "HTTPS_PROXY", "BILLING_KEY", "OTHER"]
                .map(String::from)
                .to_vec(),
            files: vec![],
        };
        let of = |p: &Project, i: usize| read_by(p, &p.services[i], &file);
        let signs: Vec<bool> = (0..p.services.len())
            .map(|i| of(&p, i).contains("JWT_SIGNING_KEY"))
            .collect();
        assert_eq!(signs.iter().filter(|s| **s).count(), 1, "{signs:?}");
        assert!(of(&p, 1).contains("HTTPS_PROXY") && !of(&p, 1).contains("OTHER"));

        let code = |code: &str| sb_model::Step::Code {
            id: "own".into(),
            code: code.into(),
            metric: None,
        };
        p.services[1].jobs.clear();
        p.services[1].consumers[0].steps.push(code(
            "let k = std::env::var(\"PARTNER_TOKEN\")?; read(\"BILLING_KEY\");",
        ));
        let names = of(&p, 1);
        assert!(names.contains("PARTNER_TOKEN") && names.contains("BILLING_KEY"));
        assert!(!of(&p, 0).contains("PARTNER_TOKEN"));
    }
}
