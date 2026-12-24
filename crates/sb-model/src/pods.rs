//! How the project runs in containers, from the Infra page: the resources each container gets, the admin interfaces
//! that come with the stack, and the reverse proxy (Traefik) in front of it.
//!
//! Nothing here changes the generated Rust: it only shapes the compose file and the Traefik configuration that the
//! "Exporter l'infra" button writes (`docker-compose.override.yml`, Traefik, Garage).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The values `restart` accepts (the restart policies of compose).
pub const RESTART_POLICIES: [&str; 4] = ["no", "always", "on-failure", "unless-stopped"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct PodsConfig {
    /// The CPUs the containers may run on (`0-5`, `0,2,4`). Empty: any.
    pub cpuset: String,
    /// The restart policy of every container: `no`, `always`, `on-failure` or `unless-stopped`.
    pub restart: String,
    /// Memory of each generated service (`160m`, `1g`). Swap is capped to the same amount.
    pub service_memory: String,
    /// Memory of the Kafka broker.
    pub kafka_memory: String,
    /// Memory of PostgreSQL.
    pub postgres_memory: String,
    /// Size of a log file of a container (`512k`, `10m`, `1g`): past it, Docker starts another one.
    pub log_max_size: String,
    /// Log files kept per container, the oldest is deleted. The proxy has its own limit (`traefik.logMaxSize`,
    /// `traefik.logMaxFiles`).
    pub log_max_files: u32,
    /// Publishes the ports of the services, and of the admin interfaces when Traefik is off, on `127.0.0.1`. With Traefik, an
    /// admin interface that is not in `traefik.publicAdmin` always has its port there: it has no other way in.
    pub publish_ports: bool,
    /// A file of `NAME=value` lines (secrets, keys, addresses) that stays out of the project: each generated service gets the
    /// variables it reads, and only those. `docker compose` reads it (`--env-file`, or `COMPOSE_ENV_FILES`; a `.env` next to the
    /// compose file is read without being named). Empty: none.
    pub env_file: String,
    /// Adminer, a web interface for PostgreSQL.
    pub adminer: bool,
    /// Kafka UI (kafbat), a web interface for the broker.
    pub kafka_ui: bool,
    /// Garage, an S3-compatible store, for the services that have an object step: its buckets and the access key of
    /// the services are made by the stack. Off: the store is the one the environment file names.
    pub garage: bool,
    pub traefik: TraefikConfig,
}

impl Default for PodsConfig {
    fn default() -> Self {
        Self {
            cpuset: String::new(),
            restart: "unless-stopped".into(),
            service_memory: "160m".into(),
            kafka_memory: "768m".into(),
            postgres_memory: "256m".into(),
            log_max_size: "10m".into(),
            log_max_files: 3,
            publish_ports: true,
            env_file: String::new(),
            adminer: true,
            kafka_ui: true,
            garage: true,
            traefik: TraefikConfig::default(),
        }
    }
}

impl PodsConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The bucket the stack makes for the variable of an object step: `AVATAR_BUCKET` gives `avatar-bucket`. A bucket
/// name has 3 to 63 lower case letters, digits and `-`.
pub fn bucket_name(env: &str) -> String {
    let mut name: String = env
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    name = name.trim_matches('-').to_string();
    if name.len() < 3 {
        name = format!("bucket-{name}");
    }
    name.truncate(63);
    name.trim_end_matches('-').to_string()
}

/// An admin interface of the stack. None is on the proxy unless `publicAdmin` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum AdminUi {
    /// The dashboard of Traefik.
    Dashboard,
    Adminer,
    KafkaUi,
    /// The mails the stack caught, with the links they hold.
    Mailpit,
}

impl AdminUi {
    pub const ALL: [AdminUi; 4] = [
        AdminUi::Dashboard,
        AdminUi::Adminer,
        AdminUi::KafkaUi,
        AdminUi::Mailpit,
    ];
}

/// The reverse proxy: one host per frontend, and the API of the services on its own host. The admin interfaces stay on
/// `127.0.0.1` unless they are opened one by one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TraefikConfig {
    pub enabled: bool,
    /// The public domain (`example.com`): HTTPS with Let's Encrypt certificates. Empty: plain HTTP on `*.localhost`.
    pub domain: String,
    /// The e-mail of the Let's Encrypt account. Required with a domain.
    pub acme_email: String,
    /// Port of the host for HTTP (80: Let's Encrypt needs it reachable from the internet).
    pub http_port: u16,
    /// Port of the host for HTTPS. Unused without a domain.
    pub https_port: u16,
    /// The dashboard of Traefik, on a port of `127.0.0.1` (or on its own host, see `publicAdmin`).
    pub dashboard: bool,
    /// The admin interfaces the proxy serves to the outside, each on its own host. Empty (the default): none, they are reached
    /// on `127.0.0.1`. Needs `adminAuthEnv` or `adminAllow`; with both, a visitor needs both.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub public_admin: Vec<AdminUi>,
    /// The environment variable that holds the login of the public admin interfaces: one `user:hash` line as written by
    /// `htpasswd -nB user`. In a `.env` file, between single quotes: the hash has `$` in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub admin_auth_env: String,
    /// The addresses the public admin interfaces answer to (`203.0.113.7`, `198.51.100.0/24`, `2001:db8::/32`). Never the
    /// networks of Docker (`172.16.0.0/12`): a visitor that comes over IPv6 may arrive with the address of the gateway.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub admin_allow: Vec<String>,
    /// The same login written in the project itself. Prefer `adminAuthEnv`, which keeps the hash out of it.
    pub admin_auth: String,
    /// Requests per second one client may send to the API, on average.
    pub rate_average: u32,
    /// Requests one client may send at once above the average.
    pub rate_burst: u32,
    /// Lower limits for some services, on top of the one of the API. One count per address (per /64 in IPv6: a visitor owns a
    /// whole one).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rate_limits: Vec<ServiceRateLimit>,
    /// Size of a log file of the proxy, which writes more than the other containers.
    pub log_max_size: String,
    /// Log files kept for the proxy.
    pub log_max_files: u32,
    pub hosts: TraefikHosts,
    /// The frontends served through the proxy: dev servers running on the host, or built and served by the stack (`upstream`).
    pub frontends: Vec<Frontend>,
}

impl Default for TraefikConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            domain: String::new(),
            acme_email: String::new(),
            http_port: 80,
            https_port: 443,
            dashboard: true,
            public_admin: vec![],
            admin_auth_env: String::new(),
            admin_allow: vec![],
            admin_auth: String::new(),
            rate_average: 100,
            rate_burst: 200,
            rate_limits: vec![],
            log_max_size: "50m".into(),
            log_max_files: 5,
            hosts: TraefikHosts::default(),
            frontends: vec![],
        }
    }
}

impl TraefikConfig {
    /// HTTPS, with certificates: only with a public domain.
    pub fn tls(&self) -> bool {
        !self.domain.trim().is_empty()
    }

    /// Whether the proxy serves this admin interface to the outside.
    pub fn opens(&self, ui: AdminUi) -> bool {
        self.enabled && self.public_admin.contains(&ui)
    }

    /// `sub.domain`, or the domain itself for an empty `sub`. Without a domain: `sub.localhost`.
    pub fn fqdn(&self, sub: &str) -> String {
        let domain = match self.domain.trim() {
            "" => "localhost",
            d => d,
        };
        match sub.trim() {
            "" => domain.to_string(),
            sub => format!("{sub}.{domain}"),
        }
    }

    /// The address a browser reaches `sub` at, with the port when it is not the default of the scheme.
    pub fn url(&self, sub: &str) -> String {
        let host = self.fqdn(sub);
        match (self.tls(), self.http_port, self.https_port) {
            (true, _, 443) => format!("https://{host}"),
            (true, _, port) => format!("https://{host}:{port}"),
            (false, 80, _) => format!("http://{host}"),
            (false, port, _) => format!("http://{host}:{port}"),
        }
    }
}

/// What one address may send to one service through the proxy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRateLimit {
    /// The name of the service. Its `/.well-known/...` paths are left out: they only have the limit of the API.
    pub service: String,
    /// Requests per second, on average.
    pub average: u32,
    /// Requests accepted at once above the average.
    pub burst: u32,
}

/// The sub-domain of each host the proxy serves (`adminer` gives `adminer.example.com`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TraefikHosts {
    /// The HTTP routes of the services.
    pub api: String,
    pub dashboard: String,
    pub adminer: String,
    pub kafka_ui: String,
    /// Mailpit, when the project has a mail service.
    pub mailpit: String,
    /// Garage, when a service has an object step: where a browser sends and reads the files (signed URLs).
    pub s3: String,
}

impl Default for TraefikHosts {
    fn default() -> Self {
        Self {
            api: "api".into(),
            dashboard: "traefik".into(),
            adminer: "adminer".into(),
            kafka_ui: "kafka".into(),
            mailpit: "mail".into(),
            s3: "s3".into(),
        }
    }
}

/// A frontend behind the proxy: a dev server on the host (Vite, for instance, listening on every interface), or a service of
/// the stack that serves its build (`upstream`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Frontend {
    /// Lower case letters, digits and `-`: names the routers and middlewares. For the services that read the
    /// `X-Frontend-ID` header, it is also the value of that header and the prefix (`/<name>`) of the calls.
    pub name: String,
    /// Its sub-domain. Empty: the domain itself.
    #[serde(default)]
    pub host: String,
    /// The port its dev server listens on, on the host. Not used when `upstream` is set, and can then be left out.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub port: u16,
    /// The address of a service of the stack that serves the built frontend (`http://frontend:8080`), written as it is in the
    /// configuration of the proxy. The service itself is yours to add, in a compose file of your own. Empty: the dev server on
    /// `port`, which hands its sources to whoever reaches it: for development only.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub upstream: String,
}

fn is_zero(port: &u16) -> bool {
    *port == 0
}

/// The name of the host inside the containers.
const DOCKER_HOST: &str = "host.docker.internal";

impl Frontend {
    /// Where the proxy finds it.
    pub fn url(&self) -> String {
        match self.upstream.as_str() {
            "" => format!("http://{DOCKER_HOST}:{}", self.port),
            address => address.to_string(),
        }
    }

    /// Whether it runs on the host, outside of the stack.
    pub fn on_host(&self) -> bool {
        split_upstream(&self.url()).is_some_and(|(host, _)| host.eq_ignore_ascii_case(DOCKER_HOST))
    }
}

/// The host and the port of an `http://host[:port]` address.
fn split_upstream(text: &str) -> Option<(&str, Option<&str>)> {
    let rest = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"))?;
    Some(match rest.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (rest, None),
    })
}

/// A memory amount of compose: a number and an optional unit (`b`, `k`, `m`, `g`).
pub fn is_memory(text: &str) -> bool {
    let digits = text.trim_end_matches(['b', 'k', 'm', 'g']);
    text.len() - digits.len() <= 1
        && !digits.is_empty()
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The size of a log file: a number and its unit (`k`, `m`, `g`), without which Docker would count bytes.
pub fn is_log_size(text: &str) -> bool {
    is_memory(text) && text.ends_with(['k', 'm', 'g'])
}

/// A list of CPUs: numbers and ranges separated by commas (`0-5`, `0,2,4-7`).
pub fn is_cpuset(text: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit());
    text.split(',').all(|part| match part.split_once('-') {
        Some((from, to)) => {
            number(from) && number(to) && from.parse::<u32>().ok() <= to.parse::<u32>().ok()
        }
        None => number(part),
    })
}

/// One label of a host name: letters, digits and `-`, not at the ends.
fn is_label(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 63
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A host name in lower case: labels separated by dots (`example.com`, `adminer`, `a.b`).
pub fn is_host(text: &str) -> bool {
    text.len() <= 253 && text.split('.').all(is_label)
}

/// A name usable in a router or a middleware: a single label starting with a letter.
pub fn is_frontend_name(text: &str) -> bool {
    is_label(text) && text.starts_with(|c: char| c.is_ascii_lowercase())
}

/// A `user:hash` line of htpasswd, on one line and without what would break out of a YAML string.
pub fn is_htpasswd(text: &str) -> bool {
    text.split_once(':').is_some_and(|(user, hash)| {
        !user.is_empty()
            && !hash.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
    })
}

/// Why an address or a network (`203.0.113.7`, `198.51.100.0/24`) cannot be let in to the admin interfaces, if it cannot.
pub fn allowed_network_problem(text: &str) -> Option<&'static str> {
    use std::net::IpAddr;
    const SHAPE: &str =
        "an address (`203.0.113.7`, `2001:db8::1`) or a network (`198.51.100.0/24`)";
    let (ip, length) = match text.split_once('/') {
        Some((ip, length)) => (ip, Some(length)),
        None => (text, None),
    };
    let Ok(ip) = ip.parse::<IpAddr>() else {
        return Some(SHAPE);
    };
    let whole = if ip.is_ipv4() { 32 } else { 128 };
    let length = match length.map(str::parse::<u32>) {
        None => whole,
        Some(Ok(length)) if length <= whole => length,
        Some(_) => return Some(SHAPE),
    };
    if length == 0 {
        return Some("every address: that is no protection");
    }
    match ip {
        IpAddr::V4(ip) => {
            // The two networks overlap when they agree on the shorter of their prefixes.
            let shared = 32 - length.min(12);
            let docker = u32::from(std::net::Ipv4Addr::new(172, 16, 0, 0));
            (u32::from(ip) >> shared == docker >> shared).then_some(
                "it holds the networks of Docker (172.16.0.0/12): a visitor that comes over IPv6 may arrive with the address of the gateway, and would be let in",
            )
        }
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map(|_| "an IPv4 address is written as one, not mapped into IPv6"),
    }
}

/// Why an address cannot be the upstream of a frontend, if it cannot.
pub fn upstream_problem(text: &str) -> Option<&'static str> {
    const SHAPE: &str = "it is written `http://service:port` (or `https://`), without a path, like `http://frontend:8080`";
    let Some((host, port)) = split_upstream(text) else {
        return Some(SHAPE);
    };
    // The name of a service of compose may have upper case letters and `_`.
    let named = host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    let numbered = port.is_none_or(|p| {
        p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|p| p != 0)
    });
    if !named || !numbered {
        return Some(SHAPE);
    }
    (host.eq_ignore_ascii_case("localhost") || host.starts_with("127.") || host == "0.0.0.0").then_some(
        "inside the stack, that address is the container of the proxy itself: name the service that serves the frontend",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_cpus_and_hosts_are_checked() {
        for ok in ["160m", "1g", "64", "512k"] {
            assert!(is_memory(ok), "{ok}");
        }
        for bad in ["", "m", "0m", "1.5g", "160M", "160mb", "-1m"] {
            assert!(!is_memory(bad), "{bad}");
        }
        for ok in ["0", "0-5", "0,2,4-7"] {
            assert!(is_cpuset(ok), "{ok}");
        }
        for bad in ["", "a", "5-0", "0-", "0,,1", "0 - 5"] {
            assert!(!is_cpuset(bad), "{bad}");
        }
        assert!(is_host("example.com") && is_host("adminer") && is_host("a-b.c"));
        assert!(!is_host("") && !is_host("Example.com") && !is_host("-a.com") && !is_host("a..b"));
        assert!(is_htpasswd("admin:$2y$05$abc.def/ghi"));
        assert!(!is_htpasswd("admin") && !is_htpasswd("a:b\nc:d") && !is_htpasswd("a:\"b"));
    }

    #[test]
    fn a_project_written_with_the_former_broker_setting_still_opens() {
        let mut json = serde_json::to_value(crate::Project::new("demo")).unwrap();
        json["broker"] = serde_json::json!({ "bootstrapServers": "localhost:9092" });
        let project: crate::Project = serde_json::from_value(json).unwrap();
        assert_eq!(project.name, "demo");
    }

    #[test]
    fn a_bucket_is_named_after_its_variable() {
        assert_eq!(bucket_name("AVATAR_BUCKET"), "avatar-bucket");
        assert_eq!(bucket_name("_B_"), "bucket-b");
        let long = bucket_name(&format!("{}_X", "A".repeat(62)));
        assert_eq!(long, "a".repeat(62));
    }

    #[test]
    fn hosts_follow_the_domain() {
        let mut t = TraefikConfig::default();
        assert_eq!(t.url("adminer"), "http://adminer.localhost");
        assert_eq!(t.url(""), "http://localhost");
        t.http_port = 8080;
        assert_eq!(t.url("api"), "http://api.localhost:8080");
        t.domain = "example.com".into();
        assert_eq!(t.url("api"), "https://api.example.com");
        assert_eq!(t.url(""), "https://example.com");
        t.https_port = 8443;
        assert_eq!(t.url("api"), "https://api.example.com:8443");
    }

    #[test]
    fn a_default_configuration_is_not_written() {
        let project = crate::Project::new("demo");
        let json = serde_json::to_value(&project).unwrap();
        assert!(json.get("pods").is_none());
        // And a file that sets one value keeps the defaults of the others.
        let pods: PodsConfig = serde_json::from_str(r#"{ "cpuset": "0-5" }"#).unwrap();
        assert_eq!(pods.service_memory, "160m");
        assert!(pods.adminer && !pods.traefik.enabled);
    }

    #[test]
    fn an_admin_interface_is_opened_one_by_one_and_never_without_a_protection() {
        let mut p = crate::sample::orders();
        p.pods.traefik.enabled = true;
        assert!(!AdminUi::ALL.iter().any(|ui| p.pods.traefik.opens(*ui)));
        // A login set before the interfaces were closed by default: it protects nothing any more, and says so.
        p.pods.traefik.admin_auth = "admin:$2y$05$hash".into();
        assert_eq!(codes(&p), ["W_PODS_ADMIN_CLOSED"]);
        p.pods.traefik.public_admin = vec![AdminUi::KafkaUi];
        assert!(codes(&p).is_empty() && p.pods.traefik.opens(AdminUi::KafkaUi));

        p.pods.traefik.admin_auth.clear();
        assert_eq!(codes(&p), ["E_PODS_ADMIN_OPEN"]);
        p.pods.traefik.admin_auth_env = "admin auth".into();
        assert_eq!(codes(&p), ["E_PODS_ADMIN_AUTH_ENV"]);
        p.pods.traefik.admin_auth_env = "ADMIN_AUTH".into();
        assert!(codes(&p).is_empty());
        p.pods.traefik.admin_auth_env.clear();
        p.pods.traefik.admin_allow = vec!["203.0.113.7".into()];
        assert!(codes(&p).is_empty());
        p.pods.traefik.admin_allow.push("172.18.0.1".into());
        assert_eq!(codes(&p), ["E_PODS_ADMIN_ALLOW"]);
        // Off, the proxy opens nothing.
        p.pods.traefik.enabled = false;
        assert!(codes(&p).is_empty() && !p.pods.traefik.opens(AdminUi::KafkaUi));
    }

    #[test]
    fn a_network_that_holds_the_gateway_of_docker_is_not_let_in() {
        for ok in [
            "203.0.113.7",
            "198.51.100.0/24",
            "172.32.0.0/16",
            "172.15.255.255",
            "10.0.0.0/8",
            "2001:db8::/32",
        ] {
            assert_eq!(allowed_network_problem(ok), None, "{ok}");
        }
        for bad in [
            "172.16.0.0/12",
            "172.17.0.1",
            "172.31.255.0/24",
            "172.0.0.0/8",
            "128.0.0.0/1",
            "0.0.0.0/0",
            "::/0",
            "::ffff:172.17.0.1",
            "203.0.113.7/33",
            "home",
            "",
        ] {
            assert!(allowed_network_problem(bad).is_some(), "{bad}");
        }
    }

    fn codes(project: &crate::Project) -> Vec<String> {
        crate::validate(project)
            .into_iter()
            .filter(|d| d.path.starts_with("/pods"))
            .map(|d| d.code)
            .collect()
    }

    #[test]
    fn the_settings_are_validated() {
        let mut p = crate::sample::orders();
        assert!(codes(&p).is_empty());
        p.pods.cpuset = "all".into();
        p.pods.restart = "sometimes".into();
        p.pods.service_memory = "lots".into();
        assert_eq!(
            codes(&p),
            ["E_PODS_CPUSET", "E_PODS_RESTART", "E_PODS_MEMORY"]
        );

        // The proxy is only checked when it is on.
        let mut p = crate::sample::orders();
        p.pods.traefik.domain = "Not A Domain".into();
        assert!(codes(&p).is_empty());
        p.pods.traefik.enabled = true;
        assert_eq!(codes(&p), ["E_PODS_DOMAIN", "E_PODS_ACME_EMAIL"]);
        p.pods.traefik.domain = "example.com".into();
        p.pods.traefik.acme_email = "ops@example.com".into();
        assert!(codes(&p).is_empty());

        // The host of the object store counts only when the stack has one.
        p.pods.traefik.public_admin = AdminUi::ALL.to_vec();
        p.pods.traefik.admin_auth_env = "ADMIN_AUTH".into();
        p.pods.traefik.hosts.s3 = "adminer".into();
        assert!(codes(&p).is_empty());
        crate::sample::add_jwt(&mut p);
        crate::sample::add_avatars(&mut p);
        assert_eq!(codes(&p), ["E_PODS_HOST_DUPLICATE"]);
        p.pods.garage = false;
        assert!(codes(&p).is_empty());
        let mut p = {
            let mut fresh = crate::sample::orders();
            fresh.pods = p.pods.clone();
            fresh.pods.garage = true;
            fresh.pods.traefik.hosts.s3 = "s3".into();
            fresh
        };

        // Frontends: names and hosts are each unique.
        let front = |name: &str, host: &str| Frontend {
            name: name.into(),
            host: host.into(),
            port: 5173,
            upstream: "http://frontend:8080".into(),
        };
        p.pods.traefik.frontends = vec![
            front("admin", "admin"),
            front("admin", "adminer"),
            front("Site", ""),
        ];
        assert_eq!(
            codes(&p),
            [
                "E_PODS_FRONTEND_NAME",
                "E_PODS_FRONTEND_NAME",
                "E_PODS_HOST_DUPLICATE",
            ]
        );
    }

    #[test]
    fn the_logs_of_the_containers_are_bounded() {
        // A project written before the setting, or with a part of it, has the default for the rest.
        let pods: PodsConfig = serde_json::from_str(
            r#"{ "cpuset": "0-5", "traefik": { "enabled": true, "logMaxSize": "100m" } }"#,
        )
        .unwrap();
        assert_eq!((pods.log_max_size.as_str(), pods.log_max_files), ("10m", 3));
        let t = &pods.traefik;
        assert_eq!((t.log_max_size.as_str(), t.log_max_files), ("100m", 5));

        let mut p = crate::sample::orders();
        p.pods.traefik.enabled = true;
        for ok in ["512k", "10m", "1g"] {
            p.pods.log_max_size = ok.into();
            assert!(codes(&p).is_empty(), "{ok}");
        }
        // Without a unit it would be bytes: a new file at every line.
        for bad in ["", "10", "10b", "0m", "10M", "10mb", "-1"] {
            p.pods.log_max_size = bad.into();
            assert_eq!(codes(&p), ["E_PODS_LOGS"], "{bad}");
        }
        p.pods.log_max_size = "10m".into();
        p.pods.log_max_files = 0;
        p.pods.traefik.log_max_size = "lots".into();
        p.pods.traefik.log_max_files = 0;
        assert_eq!(codes(&p), ["E_PODS_LOGS"; 3]);
        // The proxy is only checked when it is on.
        p.pods.traefik.enabled = false;
        assert_eq!(codes(&p), ["E_PODS_LOGS"]);
    }

    #[test]
    fn a_rate_limit_names_a_service_of_the_project_once() {
        let mut p = crate::sample::orders();
        p.pods.traefik.enabled = true;
        let json = serde_json::to_value(&p.pods.traefik).unwrap();
        assert!(json.get("rateLimits").is_none());

        let name = p.services[0].name.clone();
        p.pods.traefik.rate_limits = serde_json::from_value(serde_json::json!([
            { "service": name, "average": 20, "burst": 100 },
        ]))
        .unwrap();
        assert!(codes(&p).is_empty(), "{:?}", codes(&p));

        let mut again = p.pods.traefik.rate_limits[0].clone();
        again.average = 0;
        p.pods.traefik.rate_limits.push(again);
        assert_eq!(codes(&p), ["E_PODS_RATE_LIMIT", "E_PODS_RATE_LIMIT"]);
        p.pods.traefik.rate_limits.remove(0);
        p.pods.traefik.rate_limits[0].average = 1;
        p.pods.traefik.rate_limits[0].service = "Nobody".into();
        assert_eq!(codes(&p), ["E_PODS_RATE_LIMIT"]);
    }

    #[test]
    fn a_public_frontend_is_served_by_the_stack_and_not_by_a_dev_server() {
        let mut p = crate::sample::orders();
        p.pods.traefik.enabled = true;
        // The port is all a dev server needs; an address of the stack goes without one.
        p.pods.traefik.frontends = serde_json::from_value(serde_json::json!([
            { "name": "app", "host": "app", "port": 5173 },
            { "name": "site", "upstream": "http://frontend:8080" },
        ]))
        .unwrap();
        assert!(codes(&p).is_empty(), "{:?}", codes(&p));
        let json = serde_json::to_value(&p.pods.traefik.frontends).unwrap();
        assert!(json[0].get("upstream").is_none() && json[1].get("port").is_none());

        // With a domain, anyone can read what the dev server serves.
        p.pods.traefik.domain = "example.com".into();
        p.pods.traefik.acme_email = "ops@example.com".into();
        let found: Vec<_> = crate::validate(&p)
            .into_iter()
            .filter(|d| d.path.starts_with("/pods"))
            .map(|d| (d.code, d.path))
            .collect();
        let dev = (
            "W_PODS_FRONTEND_DEV".to_string(),
            "/pods/traefik/frontends/0/upstream".to_string(),
        );
        assert_eq!(found, [dev]);
        p.pods.traefik.frontends[0].upstream = "http://host.docker.internal:5173".into();
        assert_eq!(codes(&p), ["W_PODS_FRONTEND_DEV"]);
        p.pods.traefik.frontends[0].upstream = "http://front_app".into();
        assert!(codes(&p).is_empty());

        // Neither a port nor an address, then an address without its scheme.
        p.pods.traefik.domain.clear();
        p.pods.traefik.frontends[1].upstream.clear();
        assert_eq!(codes(&p), ["E_PODS_PORT"]);
        p.pods.traefik.frontends[1].upstream = "frontend:8080".into();
        assert_eq!(codes(&p), ["E_PODS_FRONTEND_UPSTREAM"]);
    }

    #[test]
    fn an_upstream_is_an_address_the_proxy_can_reach() {
        for ok in [
            "http://frontend:8080",
            "http://frontend",
            "https://web.internal:8443",
            "http://10.0.0.4:80",
        ] {
            assert_eq!(upstream_problem(ok), None, "{ok}");
        }
        for bad in [
            "",
            "frontend:8080",
            "ftp://frontend",
            "http://",
            "http://:80",
            "http://frontend:0",
            "http://frontend:+80",
            "http://frontend:80800",
            "http://frontend:",
            "http://frontend/app",
            "http://user@frontend",
            "http://a\"b",
            "http://a\nb",
            "http://localhost:5173",
            "http://127.0.0.1:5173",
            "http://0.0.0.0:5173",
        ] {
            assert!(upstream_problem(bad).is_some(), "{bad}");
        }
    }
}
