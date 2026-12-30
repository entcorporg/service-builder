//! The right column of the Architecture page: the project, a service or a topic, edited in place.
//!
//! Every field applies when it is left (Enter or focus out), as in the web version. The logic of the handlers (the steps)
//! is edited in place, in their cards; a route opens the API page, a mail the mail editor.

use std::collections::HashSet;

use eframe::egui::{self, Frame, Margin, RichText, Sense, Stroke, Ui};
use sb_app::rename;
use sb_model::names::{is_pascal_ident, is_snake_ident, is_topic_name};
use sb_model::{
    BodyFormat, Consumer, ConsumerRetry, FieldType, HttpMethod, Job, MAX_CONSUMER_ATTEMPTS,
    MAX_CONSUMER_BACKOFF_MS, MessageKind, Project, Route, Rpc, Service, ServiceKind,
};

use super::canvas::{Sel, select};
use super::common::{
    add_message, card, choice, commit_entry, danger_button, empty, field, icon_btn, link, number,
    section, separator, unique,
};
use super::editors::{delete_service, delete_topic};
use super::steps::{Flow, Loc};
use crate::app::App;
use crate::fonts::Weight;
use crate::theme::*;

#[derive(Default)]
pub struct InspectorState {
    /// The cards that opened by themselves (the only one of its kind), so that they can be closed afterwards.
    auto_opened: HashSet<String>,
}

// ---- building blocks ----

/// The "+" button of a section; `true` when clicked.
pub(super) fn add_button(ui: &mut Ui, tip: &str, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| icon_btn(ui, "plus", tip, false).clicked())
        .inner
}

pub(super) fn names_of(p: &Project, kind: MessageKind) -> Vec<String> {
    p.messages
        .iter()
        .filter(|m| m.kind == kind)
        .map(|m| m.name.clone())
        .collect()
}

fn svc_mut<'a>(p: &'a mut Project, name: &str) -> Option<&'a mut Service> {
    p.services.iter_mut().find(|s| s.name == name)
}

/// `420` → `7 min`, `3600` → `1 h`: the period of a job, as a person says it.
fn every_label(secs: u32) -> String {
    if secs.is_multiple_of(86400) {
        format!("{} j", secs / 86400)
    } else if secs.is_multiple_of(3600) {
        format!("{} h", secs / 3600)
    } else if secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        format!("{secs} s")
    }
}

/// The small title over the steps of a handler.
fn steps_title(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.label(
        RichText::new("LOGIQUE")
            .size(11.0)
            .semibold()
            .extra_letter_spacing(0.9)
            .color(FAINT),
    );
}

/// A card is open by itself when it is the only one of its list (once: the user can close it).
fn open_alone(app: &mut App, id: &str, count: usize) {
    if count == 1 && app.inspector.auto_opened.insert(id.to_string()) {
        app.open.insert(id.to_string());
    }
}

// ---- the inspector ----

/// The inspector of the current selection (`app.canvas.selected`), drawn in the column it is given (410 px).
pub fn show(app: &mut App, ui: &mut Ui) {
    match app.canvas.selected.clone() {
        Some(Sel::Service(name)) => service(app, ui, &name),
        Some(Sel::Topic(name)) => topic(app, ui, &name),
        Some(Sel::Domain(name)) => super::domains::inspect(app, ui, &name),
        Some(Sel::Messages(_)) => super::schemas::messages(app, ui),
        None => project(app, ui),
    }
}

fn project(app: &mut App, ui: &mut Ui) {
    Frame::new()
        .inner_margin(Margin {
            left: 0,
            right: 0,
            top: 6,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.label(RichText::new("Rien de sélectionné").size(LG).bold());
            for text in [
                "Cliquez sur un service ou un topic dans le canvas pour configurer ses RPC, ses consumers et leur logique.",
                "Glissez un Service ou un Topic depuis la colonne de gauche pour construire votre architecture.",
            ] {
                ui.add(egui::Label::new(RichText::new(text).line_height(Some(lh(BASE))).color(MUTED)).wrap());
            }
        });

    super::domains::overview(app, ui);

    let attempts = app.project().outbox.max_attempts;
    let set = section(
        ui,
        "Publication des événements",
        "publish",
        |_| {},
        |ui| {
            field(
                ui,
                "Tentatives",
                "Chaque événement publié passe par l’outbox du service (même transaction que le flow). Si Kafka le refuse après ce nombre de tentatives, il est déplacé sur <topic>.dlq.",
                |ui| number(ui, "outbox-attempts", i64::from(attempts), 1, 100),
            )
        },
    );
    if let Some(v) = set {
        app.edit(|p| p.outbox.max_attempts = v.clamp(1, 100) as u32);
    }

    // The document of the routes is always written with the export; this only decides whether the services serve it.
    let openapi = app.project().openapi.clone();
    let (serve, path) = section(
        ui,
        "Spécification OpenAPI",
        "publish",
        |_| {},
        |ui| {
            let serve = field(
                ui,
                "Servir",
                "Chaque service qui a des routes écrit son document OpenAPI 3.1 (openapi.json) avec l’export. Coché, il le sert aussi sur la route ci-dessous, sans authentification.",
                |ui| {
                    crate::widgets::check(ui, openapi.serve, "Le service répond avec son document")
                },
            );
            let path = openapi.serve.then(|| {
                field(
                    ui,
                    "Route",
                    "Chemin du document sur le port HTTP de chaque service. Il ne doit pas être celui d’une route GET.",
                    |ui| commit_entry(ui, "openapi-path", &openapi.path, true, "/openapi.json", false),
                )
            });
            (serve, path.flatten())
        },
    );
    if let Some(v) = serve {
        app.edit(|p| p.openapi.serve = v);
    }
    if let Some(v) = path {
        app.edit(|p| p.openapi.path = v);
    }

    refused_fields(app, ui);
    metrics(app, ui);
    fragments(app, ui, None);
}

/// How the services say that a field of a request is refused.
fn refused_fields(app: &mut App, ui: &mut Ui) {
    use sb_model::Language;
    const NONE: &str = "Non réglée";
    const FR: &str = "Français";
    const EN: &str = "Anglais";
    separator(ui);
    let now = app.project().validation.clone();
    let (language, warn) = section(
        ui,
        "Champs refusés",
        "publish",
        |_| {},
        |ui| {
            let language = field(
                ui,
                "Langue",
                "La langue des messages des règles de champ. La réponse 400 donne alors aussi chaque champ refusé (chemin, règle, paramètres) à côté de « error ». Non réglée, un projet qui n’emploie que les premières règles garde ses réponses en anglais.",
                |ui| {
                    let shown = match now.language {
                        None => NONE,
                        Some(Language::Fr) => FR,
                        Some(Language::En) => EN,
                    };
                    choice(
                        ui,
                        "refused-language",
                        &[NONE, FR, EN].map(String::from),
                        shown,
                    )
                },
            );
            let warn = field(
                ui,
                "Textes",
                "Signale dans les problèmes les champs texte reçus par une route sans longueur maximale.",
                |ui| {
                    crate::widgets::check(
                        ui,
                        now.warn_unbounded_text,
                        "Avertir d’un texte sans longueur maximale",
                    )
                },
            );
            (language, warn)
        },
    );
    if let Some(v) = language {
        app.edit(|p| {
            p.validation.language = match v.as_str() {
                FR => Some(Language::Fr),
                EN => Some(Language::En),
                _ => None,
            }
        });
    }
    if let Some(v) = warn {
        app.edit(|p| p.validation.warn_unbounded_text = v);
    }
}

/// Where the measures of the steps go: the exporters of the project, each one ticked or not.
fn metrics(app: &mut App, ui: &mut Ui) {
    use sb_model::MetricsExporter;
    separator(ui);
    let project = app.project();
    let on = project.metrics.exporters.clone();
    let measured: usize = project
        .with_fragments()
        .services
        .iter()
        .map(|s| s.measured_steps().len())
        .sum();
    let mut toggled: Option<(MetricsExporter, bool)> = None;
    section(
        ui,
        "Métriques",
        "publish",
        |_| {},
        |ui| {
            for (exporter, name, label, hint) in [
                (
                    MetricsExporter::Prometheus,
                    "Prometheus",
                    "Chaque service répond à GET /metrics",
                    "Format texte de Prometheus, sur un port à part : METRICS_PORT (9464 pour le premier service, 9465 pour le suivant…). Demande « Authorization: Bearer $METRICS_TOKEN », ou METRICS_ALLOW_OPEN=true pour l’ouvrir.",
                ),
                (
                    MetricsExporter::Otlp,
                    "OTLP",
                    "Chaque service pousse vers OpenTelemetry",
                    "OTLP/HTTP (JSON) vers OTEL_EXPORTER_OTLP_ENDPOINT (http://localhost:4318 par défaut : un collecteur OpenTelemetry ou tout outil qui parle OTLP), toutes les OTEL_METRIC_EXPORT_INTERVAL ms (60000). En-têtes : OTEL_EXPORTER_OTLP_HEADERS.",
                ),
                (
                    MetricsExporter::Loki,
                    "Loki",
                    "Chaque service pousse une ligne par exécution",
                    "Vers LOKI_URL, dans le flux {service, step, outcome}, avec la durée en ms : à interroger en LogQL (quantile_over_time, count_over_time). LOKI_TENANT et LOKI_AUTH pour un Loki protégé.",
                ),
            ] {
                let was = on.contains(&exporter);
                if let Some(v) = field(ui, name, hint, |ui| crate::widgets::check(ui, was, label)) {
                    toggled = Some((exporter, v));
                }
            }
            empty(
                ui,
                &match (measured, on.is_empty()) {
                    (0, _) => "Aucune étape n’est mesurée : donnez un nom au champ « Mesurer sous le nom » d’un bloc de logique.".to_string(),
                    (n, true) => format!("{n} mesure(s) nommée(s) dans les blocs, mais aucun exporteur coché : rien n’est mesuré."),
                    (n, false) => format!("{n} mesure(s) : sb_step_runs_total{{service, step, outcome}} et sb_step_duration_seconds{{service, step}}."),
                },
            );
        },
    );
    if let Some((exporter, v)) = toggled {
        app.edit(move |p| {
            p.metrics.exporters.retain(|e| *e != exporter);
            if v {
                p.metrics.exporters.push(exporter);
                p.metrics.exporters.sort();
            }
        });
    }
}

fn service(app: &mut App, ui: &mut Ui, name: &str) {
    let project = app.project();
    let Some(si) = project.services.iter().position(|s| s.name == name) else {
        empty(ui, "Service introuvable.");
        return;
    };
    let svc = &project.services[si];
    let sname = svc.name.clone();

    section(
        ui,
        "Service",
        "service",
        |_| {},
        |ui| {
            if let Some(v) = field(ui, "Nom", "", |ui| {
                commit_entry(ui, ("svc-name", &svc.name), &svc.name, true, "", false)
            }) {
                if !is_pascal_ident(&v) {
                    app.say("Le nom doit être en PascalCase, par exemple Orders.");
                } else if project.service(&v).is_some() {
                    app.say(&format!("Le service {v} existe déjà."));
                } else {
                    let old = svc.name.clone();
                    app.edit(|p| rename::service(p, &old, &v));
                    select(app, Some(Sel::Service(v)));
                }
            }
            if let Some(v) = field(ui, "Port gRPC", "", |ui| {
                number(ui, ("svc-port", &sname), i64::from(svc.port), 1, 65535)
            }) {
                app.edit(|p| {
                    if let Some(s) = svc_mut(p, &sname) {
                        s.port = v as u16;
                    }
                });
            }
            if (!svc.routes.is_empty() || svc.kind != ServiceKind::Standard)
                && let Some(v) = field(
                    ui,
                    "Port HTTP",
                    if svc.kind == ServiceKind::Standard {
                        "Port de l’API HTTP (les routes ci-dessous)"
                    } else {
                        "Santé, métriques et, pour le temps réel, le flux"
                    },
                    |ui| {
                        number(
                            ui,
                            ("svc-http", &sname),
                            i64::from(svc.http_port.unwrap_or(0)),
                            1,
                            65535,
                        )
                    },
                )
            {
                app.edit(|p| {
                    if let Some(s) = svc_mut(p, &sname) {
                        s.http_port = Some(v as u16);
                    }
                });
            }
            if let Some(v) = field(
                ui,
                "Mémoire",
                "Le plafond du conteneur de ce service dans la pile générée (256m, 1g). Vide : celui de tous les services (onglet Infra). Un service qui hache des mots de passe en demande plus.",
                |ui| {
                    commit_entry(
                        ui,
                        ("svc-memory", &sname),
                        svc.memory.as_deref().unwrap_or_default(),
                        true,
                        &project.pods.service_memory,
                        true,
                    )
                },
            ) {
                if !v.is_empty() && !sb_model::pods::is_memory(&v) {
                    app.say("Une quantité de mémoire est un nombre et une unité, par exemple 256m ou 1g.");
                } else {
                    app.edit(|p| {
                        if let Some(s) = svc_mut(p, &sname) {
                            s.memory = (!v.is_empty()).then_some(v);
                        }
                    });
                }
            }
        },
    );

    separator(ui);
    super::domains::membership(app, ui, &sname, false);

    // A ready-made service has no handlers to draw: the mail service lists its mails (each opens the mail editor), the
    // real-time one shows its five names.
    match svc.kind {
        ServiceKind::Mta => {
            separator(ui);
            super::mail::mails_section(app, ui, &project, si);
            separator(ui);
            super::mail::senders_section(app, ui, &project, si);
            super::mail::failure_section(app, ui, &project, si);
        }
        ServiceKind::Realtime => super::mail::realtime_section(app, ui, &project, si),
        ServiceKind::Standard => {}
    }
    if svc.kind != ServiceKind::Standard {
        delete_service_button(app, ui, si);
        return;
    }

    rpcs(app, ui, &project, si);
    routes(app, ui, svc, &sname);
    compression(app, ui, svc, &sname);
    graphql(app, ui, svc, &sname);
    challenge(app, ui, svc, &sname);
    search_indexes(app, ui, &project, svc, &sname);
    jwks_publish(app, ui, &project, svc, &sname);
    consumers(app, ui, &project, si);
    jobs(app, ui, svc, si);
    fragments(app, ui, Some((svc, si)));
    delete_service_button(app, ui, si);
}

/// Whether the answers of the HTTP API are compressed: a setting of the service, shown once it has routes.
fn compression(app: &mut App, ui: &mut Ui, svc: &Service, sname: &str) {
    if svc.routes.is_empty() {
        return;
    }
    let current = svc.compression;
    let set = section(
        ui,
        "Compression des réponses",
        "publish",
        |_| {},
        |ui| {
            field(
                ui,
                "Compresser",
                "gzip, brotli ou zstd selon l’Accept-Encoding du client : le JSON de l’API en pèse une fraction. Les réponses de moins de 256 octets, les flux d’événements, le gRPC et les images ne le sont jamais.",
                |ui| crate::widgets::check(ui, current, "Les réponses de l’API sont compressées"),
            )
        },
    );
    if let Some(on) = set {
        let sname = sname.to_string();
        app.edit(|p| {
            if let Some(s) = svc_mut(p, &sname) {
                s.compression = on;
            }
        });
    }
}

/// Whether the service also serves its tables as a GraphQL API (SDL contract and POST /graphql): shown once it has routes.
fn graphql(app: &mut App, ui: &mut Ui, svc: &Service, sname: &str) {
    if svc.routes.is_empty() {
        return;
    }
    let current = svc.graphql;
    let (set, new_path, new_tenant, new_roles) = section(
        ui,
        "GraphQL",
        "publish",
        |_| {},
        |ui| {
            let on = field(
                ui,
                "Exposer en GraphQL",
                "Écrit le schéma dans contracts/graphql et sert POST /graphql : lecture des tables (par id et connexions paginées) et mutations qui rejouent les routes d’écriture, avec le même cookie, le même tenant et les mêmes erreurs. Les rôles autorisés à lire une table se règlent sur la table (graphqlRoles).",
                |ui| crate::widgets::check(ui, current, "Le service sert une API GraphQL"),
            );
            let path = if current {
                field(
                    ui,
                    "Chemin",
                    "Chemin de l’endpoint GraphQL (par défaut /graphql). Ce ne doit pas être celui d’une route.",
                    |ui| {
                        commit_entry(
                            ui,
                            ("graphql-path", sname),
                            svc.graphql_path.as_deref().unwrap_or("/graphql"),
                            true,
                            "/graphql",
                            false,
                        )
                    },
                )
            } else {
                None
            };
            let tenant = if current {
                field(
                    ui,
                    "Claim du tenant",
                    "Nom du claim du jeton qui porte le tenant, pour les tables à colonne tenant (par défaut tenantId, puis tenant_id). À renseigner si vos jetons l’appellent autrement, par exemple tid.",
                    |ui| {
                        commit_entry(
                            ui,
                            ("graphql-tenant-claim", sname),
                            svc.graphql_tenant_claim.as_deref().unwrap_or(""),
                            true,
                            "tenantId",
                            false,
                        )
                    },
                )
            } else {
                None
            };
            let mut roles: Vec<(String, Vec<String>)> = Vec::new();
            if current {
                for r in svc
                    .routes
                    .iter()
                    .filter(|r| r.method != HttpMethod::Get && r.body_format != BodyFormat::Csv)
                {
                    let shown = svc
                        .graphql_mutation_roles
                        .get(&r.name)
                        .map(|v| v.join(", "))
                        .unwrap_or_default();
                    let label = format!("Rôles : {}", r.name);
                    let new = field(
                        ui,
                        &label,
                        "Rôles (claims roles ou role du jeton) autorisés à appeler cette mutation GraphQL, séparés par des virgules. Vide : aucune restriction par rôle. Le contrôle a lieu avant que la route soit jouée ; sinon la réponse est ACCES_REFUSE.",
                        |ui| {
                            commit_entry(
                                ui,
                                ("graphql-mutation-roles", sname, &r.name),
                                &shown,
                                true,
                                "tous",
                                true,
                            )
                        },
                    );
                    if let Some(v) = new {
                        let list = v
                            .split(',')
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect();
                        roles.push((r.name.clone(), list));
                    }
                }
            }
            (on, path, tenant, roles)
        },
    );
    if crate::widgets::button(ui, "publish", "Configurer le GraphQL")
        .on_hover_text("Ouvre le configurateur : types, mutations, sources, requêtes racines et le schéma généré.")
        .clicked()
    {
        super::graphql::open(app, sname);
    }
    if set.is_some() || new_path.is_some() || new_tenant.is_some() || !new_roles.is_empty() {
        let sname = sname.to_string();
        app.edit(|p| {
            if let Some(s) = svc_mut(p, &sname) {
                if let Some(on) = set {
                    s.graphql = on;
                }
                if let Some(path) = new_path {
                    s.graphql_path =
                        Some(path.trim().to_string()).filter(|v| !v.is_empty() && v != "/graphql");
                }
                if let Some(claim) = new_tenant {
                    s.graphql_tenant_claim =
                        Some(claim.trim().to_string()).filter(|v| !v.is_empty());
                }
                for (name, list) in new_roles {
                    if list.is_empty() {
                        s.graphql_mutation_roles.remove(&name);
                    } else {
                        s.graphql_mutation_roles.insert(name, list);
                    }
                }
            }
        });
    }
}

/// The public keys of the tokens the service signs, published on a topic for the services that check them: which topic,
/// which seeds. Ticking it finds the topic that carries keys, or makes one with its schemas.
fn jwks_publish(app: &mut App, ui: &mut Ui, project: &Project, svc: &Service, sname: &str) {
    separator(ui);
    let current = svc.jwks_publish.clone();
    // The seeds its steps already sign with: what a first tick publishes.
    let signing: Vec<String> = {
        let mut seeds: Vec<String> = vec![];
        for step in svc.handler_steps() {
            step.walk(&mut |s| {
                let found: Vec<&String> = match s {
                    sb_model::Step::Jwks { key_envs, .. } => key_envs.iter().collect(),
                    sb_model::Step::SignJwt { key_env, .. } => vec![key_env],
                    _ => vec![],
                };
                for seed in found {
                    if !seeds.contains(seed) {
                        seeds.push(seed.clone());
                    }
                }
            });
        }
        if seeds.is_empty() {
            seeds.push("JWT_SIGNING_KEY".into());
        }
        seeds
    };
    let topics: Vec<String> = project
        .topics
        .iter()
        .filter(|t| project.is_jwks(&t.message))
        .map(|t| t.name.clone())
        .collect();
    let (on, topic, seeds) = section(
        ui,
        "Clés des jetons (JWKS)",
        "publish",
        |_| {},
        |ui| {
            let on = field(
                ui,
                "Publier",
                "Les clés publiques des jetons que le service signe sont publiées sur un topic, au démarrage puis toutes les 5 minutes (JWKS_PUBLISH_EVERY_SECS). Les services qui vérifient les jetons (« Vérifier un jeton », clés lues sur un topic) les gardent en mémoire : aucun appel entre services, et une rotation arrive dès que ce service redémarre. Jamais une clé privée.",
                |ui| {
                    crate::widgets::check(
                        ui,
                        current.is_some(),
                        "Le service publie ses clés sur un topic",
                    )
                },
            );
            let (mut topic, mut seeds) = (None, None);
            if let Some(c) = &current {
                topic = field(
                    ui,
                    "Topic",
                    "Un topic dont l’événement a la forme d’un JWKS : « keys », une liste d’un schéma aux textes kty, crv, alg, kid et x. Le service doit en être producteur.",
                    |ui| choice(ui, ("jwks-topic", sname), &topics, &c.topic),
                );
                seeds = field(
                    ui,
                    "Graines",
                    "Variables d’environnement des graines, séparées par des virgules. La première signe ; pour une rotation, mettre la nouvelle en tête et garder l’ancienne tant que ses jetons circulent.",
                    |ui| {
                        commit_entry(
                            ui,
                            ("jwks-seeds", sname),
                            &c.key_envs.join(", "),
                            true,
                            "JWT_SIGNING_KEY",
                            false,
                        )
                    },
                );
            }
            (on, topic, seeds)
        },
    );
    let sname = sname.to_string();
    if let Some(on) = on {
        app.edit(move |p| {
            if on {
                p.publish_jwks(&sname, signing);
            } else if let Some(s) = svc_mut(p, &sname) {
                s.jwks_publish = None;
            }
        });
        return;
    }
    if topic.is_some() || seeds.is_some() {
        app.edit(move |p| {
            if let Some(name) = &topic
                && let Some(t) = p.topics.iter_mut().find(|t| t.name == *name)
                && !t.producers.contains(&sname)
            {
                t.producers.push(sname.clone());
            }
            if let Some(c) = svc_mut(p, &sname).and_then(|s| s.jwks_publish.as_mut()) {
                if let Some(v) = topic {
                    c.topic = v;
                }
                if let Some(v) = seeds {
                    c.key_envs = v
                        .split(',')
                        .map(|seed| seed.trim().to_string())
                        .filter(|seed| !seed.is_empty())
                        .collect();
                }
            }
        });
    }
}

/// The proof-of-work challenge the service hands out against the robots that fill in a form: where, signed with which key, how
/// much work and for how long. The routes that ask for it have a « Vérifier un défi » block.
fn challenge(app: &mut App, ui: &mut Ui, svc: &Service, sname: &str) {
    separator(ui);
    let current = svc.challenge.clone();
    let (on, path, key_env, work, ttl) = section(
        ui,
        "Défi anti-robots",
        "publish",
        |_| {},
        |ui| {
            let on = field(
                ui,
                "Servir",
                "Un défi de preuve de travail (ALTCHA) : le navigateur du visiteur calcule un instant, un robot le fait pour chaque formulaire qu’il envoie. Sans service tiers ni suivi. Les routes qui l’exigent ont un bloc « Vérifier un défi ».",
                |ui| {
                    crate::widgets::check(
                        ui,
                        current.is_some(),
                        "Le service remet un défi à résoudre",
                    )
                },
            );
            let (mut path, mut key_env, mut work, mut ttl) = (None, None, None, None);
            if let Some(c) = &current {
                path = field(
                    ui,
                    "Route",
                    "Chemin du défi (GET) sur le port HTTP du service. Ce n’est pas celui d’une route.",
                    |ui| {
                        commit_entry(
                            ui,
                            ("challenge-path", sname),
                            &c.path,
                            true,
                            "/challenge",
                            false,
                        )
                    },
                );
                key_env = field(
                    ui,
                    "Clé de signature",
                    "Variable d’environnement qui porte la clé (16 caractères au moins), la même sur tous les réplicas. En production le service ne démarre pas sans elle.",
                    |ui| {
                        commit_entry(
                            ui,
                            ("challenge-key", sname),
                            &c.key_env,
                            true,
                            "CHALLENGE_HMAC_KEY",
                            false,
                        )
                    },
                );
                work = field(
                    ui,
                    "Travail demandé",
                    "Le nombre secret est tiré entre 0 et cette valeur : le navigateur essaie la moitié d’entre eux en moyenne. 1 000 000 prend une à deux secondes.",
                    |ui| {
                        number(
                            ui,
                            ("challenge-work", sname),
                            i64::from(c.max_number),
                            1,
                            i64::from(sb_model::MAX_CHALLENGE_NUMBER),
                        )
                    },
                );
                ttl = field(
                    ui,
                    "Validité (s)",
                    "Combien de temps un défi peut être résolu puis envoyé (10 s à 24 h). Chaque défi n’est accepté qu’une fois.",
                    |ui| {
                        number(
                            ui,
                            ("challenge-ttl", sname),
                            i64::from(c.ttl_secs),
                            10,
                            86_400,
                        )
                    },
                );
            }
            (on, path, key_env, work, ttl)
        },
    );
    let sname = sname.to_string();
    if let Some(on) = on {
        app.edit(|p| {
            if let Some(s) = svc_mut(p, &sname) {
                s.challenge = on.then(sb_model::ChallengeConfig::default);
            }
        });
    }
    if path.is_some() || key_env.is_some() || work.is_some() || ttl.is_some() {
        app.edit(|p| {
            if let Some(c) = svc_mut(p, &sname).and_then(|s| s.challenge.as_mut()) {
                if let Some(v) = path {
                    c.path = v;
                }
                if let Some(v) = key_env {
                    c.key_env = v;
                }
                if let Some(v) = work {
                    c.max_number = v.clamp(1, i64::from(sb_model::MAX_CHALLENGE_NUMBER)) as u32;
                }
                if let Some(v) = ttl {
                    c.ttl_secs = v.clamp(10, 86_400) as u32;
                }
            }
        });
    }
}

/// The search indexes of the service (Meilisearch): what the blocks « Indexer un document » and « Rechercher » name. Each
/// has the schema of its documents, the field that identifies one, and the fields a search reads, filters on and sorts by.
fn search_indexes(app: &mut App, ui: &mut Ui, project: &Project, svc: &Service, sname: &str) {
    enum Change {
        Add,
        Remove(usize),
        Name(usize, String),
        Schema(usize, String),
        Key(usize, String),
        Fields(usize, u8, String),
    }
    separator(ui);
    let schemas = names_of(project, MessageKind::Api);
    let mut add = false;
    let mut change = section(
        ui,
        "Recherche (Meilisearch)",
        "publish",
        |ui| {
            if add_button(
                ui,
                if schemas.is_empty() {
                    "Créez d’abord le schéma API des documents"
                } else {
                    "Ajouter un index de recherche"
                },
                !schemas.is_empty(),
            ) {
                add = true;
            }
        },
        |ui| {
            let mut change = None;
            if svc.search_indexes.is_empty() {
                empty(
                    ui,
                    "Aucun index. Un index garde des documents d’un schéma pour la recherche plein texte ; les blocs de recherche le nomment.",
                );
            }
            for (i, index) in svc.search_indexes.iter().enumerate() {
                let fields: Vec<String> = project
                    .message(&index.schema)
                    .map(|m| m.fields.iter().map(|f| f.name.clone()).collect())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&index.name).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, "trash", "Supprimer l’index", true).clicked() {
                            change = Some(Change::Remove(i));
                        }
                    });
                });
                if let Some(v) = field(
                    ui,
                    "Nom",
                    "En minuscules (lettres, chiffres, _ et -). MEILI_INDEX_PREFIX le préfixe dans Meilisearch.",
                    |ui| {
                        commit_entry(
                            ui,
                            ("search-name", sname, i),
                            &index.name,
                            true,
                            "products",
                            false,
                        )
                    },
                ) {
                    change = Some(Change::Name(i, v));
                }
                if let Some(v) = field(ui, "Schéma", "Le schéma API d’un document.", |ui| {
                    choice(ui, ("search-schema", sname, i), &schemas, &index.schema)
                }) {
                    change = Some(Change::Schema(i, v));
                }
                if let Some(v) = field(
                    ui,
                    "Clé",
                    "Le champ qui identifie un document (texte, uuid ou entier) : un document de même clé remplace l’ancien.",
                    |ui| choice(ui, ("search-key", sname, i), &fields, &index.key),
                ) {
                    change = Some(Change::Key(i, v));
                }
                for (which, label, hint, list) in [
                    (
                        0u8,
                        "Champs cherchés",
                        "Séparés par des virgules, du plus important au moins important. Vide : tous.",
                        &index.searchable,
                    ),
                    (
                        1,
                        "Champs filtrables",
                        "Ceux qu’une recherche peut filtrer (le tenant, un statut…).",
                        &index.filterable,
                    ),
                    (
                        2,
                        "Champs triables",
                        "Ceux par lesquels une recherche peut trier.",
                        &index.sortable,
                    ),
                ] {
                    if let Some(v) = field(ui, label, hint, |ui| {
                        commit_entry(
                            ui,
                            ("search-fields", sname, i, which),
                            &list.join(", "),
                            true,
                            "",
                            true,
                        )
                    }) {
                        change = Some(Change::Fields(i, which, v));
                    }
                }
            }
            change
        },
    );
    if add {
        change = Some(Change::Add);
    }
    let Some(change) = change else { return };
    let sname = sname.to_string();
    let first_schema = schemas.first().cloned().unwrap_or_default();
    app.edit(|p| {
        let key_of = |p: &Project, schema: &str| {
            p.message(schema)
                .and_then(|m| m.fields.first())
                .map(|f| f.name.clone())
                .unwrap_or_default()
        };
        let first_key = key_of(p, &first_schema);
        let schema_key = match &change {
            Change::Schema(_, schema) => key_of(p, schema),
            _ => String::new(),
        };
        let Some(s) = svc_mut(p, &sname) else { return };
        match change {
            Change::Add => {
                let mut name = "documents".to_string();
                let mut n = 2;
                while s.search_indexes.iter().any(|i| i.name == name) {
                    name = format!("documents{n}");
                    n += 1;
                }
                s.search_indexes.push(sb_model::SearchIndex {
                    name,
                    schema: first_schema,
                    key: first_key,
                    searchable: vec![],
                    filterable: vec![],
                    sortable: vec![],
                });
            }
            Change::Remove(i) if i < s.search_indexes.len() => {
                s.search_indexes.remove(i);
            }
            Change::Remove(_) => {}
            Change::Name(i, v) => {
                if let Some(index) = s.search_indexes.get_mut(i) {
                    let old = std::mem::replace(&mut index.name, v.clone());
                    // The blocks that named the index follow it.
                    sb_app::rename::search_index(s, &old, &v);
                }
            }
            Change::Schema(i, v) => {
                if let Some(index) = s.search_indexes.get_mut(i) {
                    index.schema = v;
                    index.key = schema_key;
                    index.searchable.clear();
                    index.filterable.clear();
                    index.sortable.clear();
                }
            }
            Change::Key(i, v) => {
                if let Some(index) = s.search_indexes.get_mut(i) {
                    index.key = v;
                }
            }
            Change::Fields(i, which, v) => {
                if let Some(index) = s.search_indexes.get_mut(i) {
                    let list = v
                        .split(',')
                        .map(|f| f.trim().to_string())
                        .filter(|f| !f.is_empty())
                        .collect();
                    match which {
                        0 => index.searchable = list,
                        1 => index.filterable = list,
                        _ => index.sortable = list,
                    }
                }
            }
        }
    });
}

fn delete_service_button(app: &mut App, ui: &mut Ui, si: usize) {
    // To another project (another window), or twice in this one: pasted from the left column.
    separator(ui);
    if crate::widgets::button(ui, "copy", "Copier le service")
        .on_hover_text(
            "Copie le service avec ses RPC, routes, tables, consumers, ses topics et leurs schémas. \
             Il se colle depuis la colonne de gauche, dans cette fenêtre ou dans une autre.",
        )
        .clicked()
        && let Some(name) = app.project().services.get(si).map(|s| s.name.clone())
    {
        app.copy_service(&name);
    }
    if danger_button(ui, "Supprimer le service").clicked() {
        delete_service(app, si);
        select(app, None);
    }
}

fn rpcs(app: &mut App, ui: &mut Ui, project: &Project, si: usize) {
    separator(ui);
    let svc = &project.services[si];
    let sname = svc.name.clone();
    let mut add = false;
    section(
        ui,
        "RPC (gRPC)",
        "callRpc",
        |ui| add = add_button(ui, "Ajouter un RPC", true),
        |ui| {
            if svc.rpcs.is_empty() {
                empty(ui, "Aucun RPC : ce service n’expose pas d’API gRPC.");
            }
            let protos = names_of(project, MessageKind::Proto);
            for (ri, rpc) in svc.rpcs.iter().enumerate() {
                let id = format!("{}/rpc/{}", svc.name, rpc.name);
                open_alone(app, &id, svc.rpcs.len());
                card(
                    app,
                    ui,
                    &id,
                    Some(SERVICE),
                    &rpc.name,
                    &format!("{} → {}", rpc.request, rpc.response),
                    |app, ui| {
                        if icon_btn(ui, "trash", &format!("Supprimer {}", rpc.name), true).clicked()
                        {
                            app.edit(|p| {
                                if let Some(s) = svc_mut(p, &sname)
                                    && ri < s.rpcs.len()
                                {
                                    s.rpcs.remove(ri);
                                }
                            });
                        }
                    },
                    |app, ui| {
                        if let Some(v) = field(ui, "Nom", "", |ui| {
                            commit_entry(ui, ("rpc-name", &sname, ri), &rpc.name, true, "", false)
                        }) {
                            if !is_pascal_ident(&v) {
                                app.say("Le nom du RPC doit être en PascalCase.");
                            } else {
                                app.edit(|p| rename::rpc(p, &sname, &rpc.name, &v));
                            }
                        }
                        for (label, current, is_request) in [
                            ("Requête", &rpc.request, true),
                            ("Réponse", &rpc.response, false),
                        ] {
                            if let Some(v) = field(ui, label, "", |ui| {
                                choice(ui, ("rpc-msg", &sname, ri, is_request), &protos, current)
                            }) {
                                app.edit(|p| {
                                    if let Some(r) =
                                        svc_mut(p, &sname).and_then(|s| s.rpcs.get_mut(ri))
                                    {
                                        if is_request {
                                            r.request = v;
                                        } else {
                                            r.response = v;
                                        }
                                    }
                                });
                            }
                        }
                        // The steps of the handler, in place, as in the web version.
                        steps_title(ui);
                        super::stepcards::steps_box(
                            app,
                            ui,
                            &rpc.steps,
                            &Loc {
                                service: si,
                                flow: Flow::Rpc(ri),
                                nest: vec![],
                            },
                        );
                    },
                );
            }
        },
    );
    if add {
        app.edit(|p| {
            let taken: Vec<&str> = p
                .services
                .iter()
                .find(|s| s.name == sname)
                .map(|s| s.rpcs.iter().map(|r| r.name.as_str()).collect())
                .unwrap_or_default();
            let name = unique("NewRpc", &taken);
            let request = add_message(p, &format!("{name}Request"), MessageKind::Proto);
            let response = add_message(p, &format!("{name}Response"), MessageKind::Proto);
            if let Some(s) = svc_mut(p, &sname) {
                s.rpcs.push(Rpc {
                    name,
                    request,
                    response,
                    steps: vec![],
                });
            }
        });
    }
}

fn method_color(m: HttpMethod) -> egui::Color32 {
    match m {
        HttpMethod::Get => OK,
        HttpMethod::Delete => ERR,
        HttpMethod::Put | HttpMethod::Patch => SERVICE,
        _ => TOPIC,
    }
}

fn routes(app: &mut App, ui: &mut Ui, svc: &Service, sname: &str) {
    separator(ui);
    let mut add = false;
    section(
        ui,
        "API HTTP",
        "publish",
        |ui| add = add_button(ui, "Ajouter une route HTTP", true),
        |ui| {
            if svc.routes.is_empty() {
                empty(
                    ui,
                    "Aucune route : ce service ne reçoit aucune requête HTTP du front.",
                );
            }
            for (ri, r) in svc.routes.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let w = ui.available_width() - 30.0;
                    let frame = Frame::new()
                        .fill(PANEL2)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_width(w - 22.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let color = method_color(r.method);
                                Frame::new()
                                    .fill(alpha(color, 41))
                                    .corner_radius(4)
                                    .inner_margin(Margin::symmetric(5, 1))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(r.method.as_str())
                                                .size(9.0)
                                                .bold()
                                                .extra_letter_spacing(0.6)
                                                .color(color),
                                        );
                                    });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let n = r.steps.len();
                                        ui.label(
                                            RichText::new(format!(
                                                "{n} étape{}",
                                                if n > 1 { "s" } else { "" }
                                            ))
                                            .size(SM)
                                            .color(MUTED),
                                        );
                                        ui.add(
                                            egui::Label::new(RichText::new(&r.path).font(mono(SM)))
                                                .truncate(),
                                        );
                                    },
                                );
                            });
                        });
                    let hit = ui
                        .interact(
                            frame.response.rect,
                            ui.make_persistent_id(("route-open", ri)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Ouvrir le configurateur d’endpoint");
                    if hit.hovered() {
                        ui.painter().rect_stroke(
                            frame.response.rect,
                            8,
                            Stroke::new(1.0, ACCENT),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if hit.clicked() {
                        super::endpoint::open(app, sname, &r.name);
                    }
                    if icon_btn(ui, "trash", &format!("Supprimer la route {}", r.name), true)
                        .clicked()
                    {
                        app.edit(|p| {
                            if let Some(s) = svc_mut(p, sname)
                                && ri < s.routes.len()
                            {
                                s.routes.remove(ri);
                            }
                        });
                    }
                });
            }
        },
    );
    if add {
        app.edit(|p| {
            let taken: Vec<&str> = p
                .services
                .iter()
                .find(|s| s.name == sname)
                .map(|s| s.routes.iter().map(|r| r.name.as_str()).collect())
                .unwrap_or_default();
            let name = unique("new_route", &taken);
            let pascal: String = name
                .split('_')
                .map(|w| {
                    let mut c = w.chars();
                    c.next()
                        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                        .unwrap_or_default()
                })
                .collect();
            let request = add_message(p, &format!("{pascal}Request"), MessageKind::Api);
            let response = add_message(p, &format!("{pascal}Response"), MessageKind::Api);
            let next_http = p
                .services
                .iter()
                .filter_map(|s| s.http_port)
                .max()
                .unwrap_or(8080)
                .max(8080)
                + 1;
            if let Some(s) = svc_mut(p, sname) {
                if s.http_port.is_none() {
                    s.http_port = Some(next_http);
                }
                s.routes.push(Route {
                    response_format: Default::default(),
                    body_format: Default::default(),
                    csv_mode: Default::default(),
                    internal: false,
                    path: format!("/{}", name.replace('_', "-")),
                    name,
                    method: HttpMethod::Get,
                    request,
                    response,
                    status: 200,
                    steps: vec![],
                });
            }
        });
    }
}

fn consumers(app: &mut App, ui: &mut Ui, project: &Project, si: usize) {
    separator(ui);
    let svc = &project.services[si];
    let sname = svc.name.clone();
    let topics: Vec<String> = project.topics.iter().map(|t| t.name.clone()).collect();
    let mut add = false;
    section(
        ui,
        "Consumers (Kafka)",
        "topic",
        |ui| {
            add = add_button(
                ui,
                if topics.is_empty() {
                    "Créez d’abord un topic"
                } else {
                    "Ajouter un consumer"
                },
                !topics.is_empty(),
            )
        },
        |ui| {
            if svc.consumers.is_empty() {
                empty(
                    ui,
                    "Aucun consumer : ce service ne réagit à aucun événement.",
                );
            }
            for (ci, c) in svc.consumers.iter().enumerate() {
                let id = format!("{}/consumer/{}", svc.name, c.name);
                open_alone(app, &id, svc.consumers.len());
                card(
                    app,
                    ui,
                    &id,
                    Some(OK),
                    &c.name,
                    &format!("⇠ {}", c.topic),
                    |app, ui| {
                        if icon_btn(ui, "trash", &format!("Supprimer {}", c.name), true).clicked() {
                            app.edit(|p| {
                                if let Some(s) = svc_mut(p, &sname)
                                    && ci < s.consumers.len()
                                {
                                    s.consumers.remove(ci);
                                }
                            });
                        }
                    },
                    |app, ui| consumer_body(app, ui, project, si, ci, &topics),
                );
            }
        },
    );
    if add {
        app.edit(|p| {
            let Some(topic) = p.topics.first().map(|t| t.name.clone()) else {
                return;
            };
            if let Some(s) = svc_mut(p, &sname) {
                let taken: Vec<String> = s.consumers.iter().map(|c| c.name.clone()).collect();
                let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
                s.consumers.push(Consumer {
                    name: unique("on_event", &refs),
                    topic,
                    group_id: None,
                    idempotent_on: None,
                    retry: None,
                    mail: None,
                    steps: vec![],
                });
            }
        });
    }
}

fn consumer_body(
    app: &mut App,
    ui: &mut Ui,
    project: &Project,
    si: usize,
    ci: usize,
    topics: &[String],
) {
    let svc = &project.services[si];
    let c = &svc.consumers[ci];
    let sname = &svc.name;
    if let Some(v) = field(ui, "Nom", "", |ui| {
        commit_entry(ui, ("cons-name", sname, ci), &c.name, true, "", false)
    }) {
        if !is_snake_ident(&v) {
            app.say("Le nom du consumer doit être en snake_case.");
        } else {
            app.edit(|p| {
                if let Some(x) = svc_mut(p, sname).and_then(|s| s.consumers.get_mut(ci)) {
                    x.name = v;
                }
            });
        }
    }
    if let Some(v) = field(ui, "Topic", "", |ui| {
        choice(ui, ("cons-topic", sname, ci), topics, &c.topic)
    }) {
        app.edit(|p| {
            if let Some(x) = svc_mut(p, sname).and_then(|s| s.consumers.get_mut(ci)) {
                x.topic = v;
            }
        });
    }
    if let Some(v) = field(ui, "Groupe", "Par défaut : service-consumer", |ui| {
        commit_entry(
            ui,
            ("cons-group", sname, ci),
            c.group_id.as_deref().unwrap_or(""),
            true,
            &format!("{}-{}", svc.name.to_lowercase(), c.name),
            true,
        )
    }) {
        app.edit(|p| {
            if let Some(x) = svc_mut(p, sname).and_then(|s| s.consumers.get_mut(ci)) {
                x.group_id = Some(v).filter(|v| !v.is_empty());
            }
        });
    }
    let keys: Vec<String> = project
        .topic(&c.topic)
        .and_then(|t| project.messages.iter().find(|m| m.name == t.message))
        .map(|m| {
            m.fields
                .iter()
                .filter(|f| {
                    !f.repeated
                        && !f.optional
                        && matches!(
                            f.ty,
                            FieldType::String
                                | FieldType::Uuid
                                | FieldType::Int32
                                | FieldType::Int64
                        )
                })
                .map(|f| f.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let none = "aucun : chaque livraison est traitée".to_string();
    let mut options = vec![none.clone()];
    options.extend(keys);
    let current = c.idempotent_on.clone().unwrap_or_else(|| none.clone());
    if let Some(v) = field(
        ui,
        "Dédoublonner sur",
        "Kafka livre au moins une fois : un événement déjà traité est ignoré, la vérification étant dans la transaction du handler. Mémorisé 7 jours.",
        |ui| choice(ui, ("cons-dedup", sname, ci), &options, &current),
    ) {
        app.edit(|p| {
            if let Some(x) = svc_mut(p, sname).and_then(|s| s.consumers.get_mut(ci)) {
                x.idempotent_on = Some(v).filter(|v| *v != none);
            }
        });
    }
    consumer_retry(app, ui, sname, ci, c.retry.unwrap_or_default());
    // The steps of the handler, in place, as in the web version.
    steps_title(ui);
    super::stepcards::steps_box(
        app,
        ui,
        &c.steps,
        &Loc {
            service: si,
            flow: Flow::Consumer(ci),
            nest: vec![],
        },
    );
}

/// How the consumer tries an event again. The defaults are not written in the project.
fn consumer_retry(app: &mut App, ui: &mut Ui, sname: &str, ci: usize, retry: ConsumerRetry) {
    let max_wait = MAX_CONSUMER_BACKOFF_MS as i64;
    let mut changed = retry;
    if let Some(v) = field(
        ui,
        "Essais avant la file d’erreurs",
        "Une panne de la base ou du réseau n’est pas comptée : l’événement attend son retour. Un événement refusé part en trois essais au plus.",
        |ui| {
            let max = i64::from(MAX_CONSUMER_ATTEMPTS);
            number(
                ui,
                ("cons-attempts", sname, ci),
                retry.attempts.into(),
                1,
                max,
            )
        },
    ) {
        changed.attempts = v as u32;
    }
    if let Some(v) = field(
        ui,
        "Première attente (ms)",
        "Double à chaque échec, à un cinquième près.",
        |ui| {
            number(
                ui,
                ("cons-backoff", sname, ci),
                retry.backoff_ms as i64,
                1,
                max_wait,
            )
        },
    ) {
        changed.backoff_ms = v as u64;
        changed.max_backoff_ms = changed.max_backoff_ms.max(changed.backoff_ms);
    }
    if let Some(v) = field(ui, "Attente la plus longue (ms)", "", |ui| {
        let value = retry.max_backoff_ms as i64;
        number(ui, ("cons-max-backoff", sname, ci), value, 1, max_wait)
    }) {
        changed.max_backoff_ms = (v as u64).max(changed.backoff_ms);
    }
    if changed != retry {
        app.edit(|p| {
            if let Some(x) = svc_mut(p, sname).and_then(|s| s.consumers.get_mut(ci)) {
                x.retry = Some(changed).filter(|r| *r != ConsumerRetry::default());
            }
        });
    }
}

fn jobs(app: &mut App, ui: &mut Ui, svc: &Service, si: usize) {
    separator(ui);
    let sname = svc.name.clone();
    let mut add = false;
    section(
        ui,
        "Tâches planifiées",
        "update",
        |ui| add = add_button(ui, "Ajouter une tâche planifiée", true),
        |ui| {
            if svc.jobs.is_empty() {
                empty(
                    ui,
                    "Aucune tâche : rien ne s’exécute ici sans requête ni événement.",
                );
            }
            for (ji, j) in svc.jobs.iter().enumerate() {
                card(
                    app,
                    ui,
                    &format!("{}/job/{}", svc.name, j.name),
                    Some(OK),
                    &j.name,
                    &format!("toutes les {}", every_label(j.every_secs)),
                    |app, ui| {
                        if icon_btn(ui, "trash", &format!("Supprimer la tâche {}", j.name), true)
                            .clicked()
                        {
                            app.edit(|p| {
                                if let Some(s) = svc_mut(p, &sname)
                                    && ji < s.jobs.len()
                                {
                                    s.jobs.remove(ji);
                                }
                            });
                        }
                    },
                    |app, ui| {
                        if let Some(v) = field(ui, "Nom", "", |ui| {
                            commit_entry(ui, ("job-name", &sname, ji), &j.name, true, "", false)
                        }) {
                            app.edit(|p| {
                                if let Some(x) = svc_mut(p, &sname).and_then(|s| s.jobs.get_mut(ji))
                                {
                                    x.name = v;
                                }
                            });
                        }
                        if let Some(v) = field(
                            ui,
                            "Toutes les",
                            "En secondes, de 1 à 2 592 000 (30 jours). Un premier passage a lieu au démarrage.",
                            |ui| {
                                number(
                                    ui,
                                    ("job-every", &sname, ji),
                                    i64::from(j.every_secs),
                                    1,
                                    2_592_000,
                                )
                            },
                        ) {
                            app.edit(|p| {
                                if let Some(x) = svc_mut(p, &sname).and_then(|s| s.jobs.get_mut(ji))
                                {
                                    x.every_secs = v as u32;
                                }
                            });
                        }
                        // The steps of the handler, in place, as in the web version.
                        steps_title(ui);
                        super::stepcards::steps_box(
                            app,
                            ui,
                            &j.steps,
                            &Loc {
                                service: si,
                                flow: Flow::Job(ji),
                                nest: vec![],
                            },
                        );
                    },
                );
            }
        },
    );
    if add {
        app.edit(|p| {
            if let Some(s) = svc_mut(p, &sname) {
                let taken: Vec<String> = s.jobs.iter().map(|j| j.name.clone()).collect();
                let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
                s.jobs.push(Job {
                    name: unique("job", &refs),
                    every_secs: 3600,
                    steps: vec![],
                });
            }
        });
    }
}

/// Fragments: steps written once, played by an `include` step wherever they are needed. Those of a service
/// (`owner`: the service and its index) are played by its handlers; the shared ones of the project (`None`) by any
/// service.
fn fragments(app: &mut App, ui: &mut Ui, owner: Option<(&Service, usize)>) {
    separator(ui);
    let project = app.project();
    let sname = owner.map(|(s, _)| s.name.clone());
    let list: &[sb_model::Fragment] = match owner {
        Some((svc, _)) => &svc.fragments,
        None => &project.fragments,
    };
    // The fragments an `include` could mean: a name is one fragment, in the service and in the project.
    let taken: Vec<String> = project
        .fragments
        .iter()
        .chain(project.services.iter().flat_map(|s| &s.fragments))
        .map(|f| f.name.clone())
        .collect();
    let mut add = false;
    section(
        ui,
        if owner.is_some() {
            "Fragments d’étapes"
        } else {
            "Fragments partagés"
        },
        "include",
        |ui| add = add_button(ui, "Ajouter un fragment", true),
        |ui| {
            if list.is_empty() {
                empty(
                    ui,
                    if owner.is_some() {
                        "Aucun fragment : une suite d’étapes répétée dans plusieurs routes (jeton, droits, enveloppe d’événement) peut s’écrire une fois ici. Pour la partager entre les services, créez-la dans le panneau du projet (rien de sélectionné)."
                    } else {
                        "Aucun fragment partagé : une suite d’étapes commune à plusieurs services (vérifier le jeton, exiger un rôle) s’écrit une fois ici ; l’étape « Fragment » de n’importe quel service la joue."
                    },
                );
            }
            for (fi, f) in list.iter().enumerate() {
                let key = match &sname {
                    Some(n) => format!("{n}/fragment/{}", f.name),
                    None => format!("/shared-fragment/{}", f.name),
                };
                let users = if owner.is_none() {
                    let n = project
                        .services
                        .iter()
                        .filter(|s| {
                            !s.fragments.iter().any(|g| g.name == f.name) && {
                                let mut hit = false;
                                for step in s
                                    .handler_steps()
                                    .chain(s.fragments.iter().flat_map(|g| &g.steps))
                                {
                                    step.walk(&mut |x| {
                                        hit |= matches!(x, sb_model::Step::Include { fragment, .. } if *fragment == f.name)
                                    });
                                }
                                hit
                            }
                        })
                        .count();
                    format!(" · joué par {n} service(s)")
                } else {
                    String::new()
                };
                card(
                    app,
                    ui,
                    &key,
                    Some(OK),
                    &f.name,
                    &format!("{} étape(s){users}", f.steps.len()),
                    |app, ui| {
                        if icon_btn(
                            ui,
                            "trash",
                            &format!("Supprimer le fragment {}", f.name),
                            true,
                        )
                        .clicked()
                        {
                            let sname = sname.clone();
                            app.edit(move |p| {
                                let list = match &sname {
                                    Some(n) => svc_mut(p, n).map(|s| &mut s.fragments),
                                    None => Some(&mut p.fragments),
                                };
                                if let Some(list) = list
                                    && fi < list.len()
                                {
                                    list.remove(fi);
                                }
                            });
                        }
                    },
                    |app, ui| {
                        if let Some(v) = field(
                            ui,
                            "Nom",
                            "Minuscules, chiffres et _ ; les étapes `Fragment` qui le jouent suivent le nouveau nom.",
                            |ui| {
                                commit_entry(
                                    ui,
                                    ("fragment-name", &sname, fi),
                                    &f.name,
                                    true,
                                    "",
                                    false,
                                )
                            },
                        ) {
                            let valid = v.starts_with(|c: char| c.is_ascii_lowercase())
                                && v.bytes().all(|b| {
                                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
                                });
                            if !valid {
                                app.say("Nom de fragment invalide (minuscules, chiffres, _).");
                            } else if taken.contains(&v) {
                                app.say(&format!("Le fragment {v} existe déjà (dans un service ou parmi les fragments partagés)."));
                            } else {
                                let (sname, old) = (sname.clone(), f.name.clone());
                                app.edit(move |p| match &sname {
                                    Some(n) => {
                                        if let Some(s) = svc_mut(p, n)
                                            && fi < s.fragments.len()
                                        {
                                            s.fragments[fi].name = v.clone();
                                            s.rename_includes(&old, &v);
                                        }
                                    }
                                    None => p.rename_shared_fragment(fi, &v),
                                });
                            }
                        }
                        steps_title(ui);
                        super::stepcards::steps_box(
                            app,
                            ui,
                            &f.steps,
                            &match owner {
                                Some((_, si)) => Loc {
                                    service: si,
                                    flow: Flow::Fragment(fi),
                                    nest: vec![],
                                },
                                None => Loc {
                                    service: super::steps::NO_SERVICE,
                                    flow: Flow::Shared(fi),
                                    nest: vec![],
                                },
                            },
                        );
                    },
                );
            }
        },
    );
    if add {
        app.edit(move |p| {
            let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
            let name = unique("fragment", &refs);
            let list = match &sname {
                Some(n) => svc_mut(p, n).map(|s| &mut s.fragments),
                None => Some(&mut p.fragments),
            };
            if let Some(list) = list {
                list.push(sb_model::Fragment {
                    name,
                    steps: vec![],
                });
            }
        });
    }
}

fn topic(app: &mut App, ui: &mut Ui, name: &str) {
    let project = app.project();
    let Some((index, t)) = project
        .topics
        .iter()
        .enumerate()
        .find(|(_, t)| t.name == name)
    else {
        empty(ui, "Topic introuvable.");
        return;
    };
    section(
        ui,
        "Topic Kafka",
        "topic",
        |_| {},
        |ui| {
            if let Some(v) = field(ui, "Nom", "Lettres, chiffres, . _ -", |ui| {
                commit_entry(ui, ("topic-name", &t.name), &t.name, true, "", false)
            }) {
                if !is_topic_name(&v) {
                    app.say("Nom de topic invalide (lettres, chiffres, . _ -).");
                } else if project.topic(&v).is_some() {
                    app.say(&format!("Le topic {v} existe déjà."));
                } else {
                    let old = t.name.clone();
                    app.edit(|p| rename::topic(p, &old, &v));
                    select(app, Some(Sel::Topic(v)));
                }
            }
            if let Some(v) = field(ui, "Événement", "Message protobuf transporté", |ui| {
                choice(
                    ui,
                    ("topic-msg", &t.name),
                    &names_of(&project, MessageKind::Event),
                    &t.message,
                )
            }) {
                app.edit(|p| {
                    if let Some(t) = p.topics.get_mut(index) {
                        t.message = v;
                        t.key_field = None;
                    }
                });
            }
            let keyable: Vec<String> = project
                .messages
                .iter()
                .find(|m| m.name == t.message)
                .map(|m| {
                    m.fields
                        .iter()
                        .filter(|f| {
                            !f.repeated
                                && !f.optional
                                && matches!(
                                    f.ty,
                                    FieldType::String
                                        | FieldType::Int32
                                        | FieldType::Int64
                                        | FieldType::Bool
                                )
                        })
                        .map(|f| f.name.clone())
                        .collect()
                })
                .unwrap_or_default();
            let none = "aucune".to_string();
            let mut options = vec![none.clone()];
            options.extend(keyable);
            let current = t.key_field.clone().unwrap_or_else(|| none.clone());
            if let Some(v) = field(
                ui,
                "Clé",
                "Les événements de même clé restent ordonnés",
                |ui| choice(ui, ("topic-key", &t.name), &options, &current),
            ) {
                app.edit(|p| {
                    if let Some(t) = p.topics.get_mut(index) {
                        t.key_field = Some(v).filter(|v| *v != none);
                    }
                });
            }
            if let Some(v) = field(ui, "Partitions", "", |ui| {
                number(
                    ui,
                    ("topic-parts", &t.name),
                    i64::from(t.partitions),
                    1,
                    10_000,
                )
            }) {
                app.edit(|p| {
                    if let Some(t) = p.topics.get_mut(index) {
                        t.partitions = v as i32;
                    }
                });
            }
            if let Some(v) = field(ui, "Réplication", "", |ui| {
                number(
                    ui,
                    ("topic-repl", &t.name),
                    i64::from(t.replication_factor),
                    1,
                    100,
                )
            }) {
                app.edit(|p| {
                    if let Some(t) = p.topics.get_mut(index) {
                        t.replication_factor = v as i16;
                    }
                });
            }
        },
    );

    separator(ui);
    section(
        ui,
        "Producteurs",
        "publish",
        |_| {},
        |ui| {
            if t.producers.is_empty() {
                empty(
                    ui,
                    "Aucun service ne produit ce topic : tirez une flèche d’un service vers lui, ou ajoutez-en un ci-dessous.",
                );
            }
            for producer in &t.producers {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(
                            ui,
                            "x",
                            &format!("Retirer {producer} des producteurs"),
                            true,
                        )
                        .clicked()
                        {
                            app.edit(|p| {
                                if let Some(t) = p.topics.get_mut(index) {
                                    t.producers.retain(|x| x != producer);
                                }
                            });
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if link(ui, producer).clicked() {
                                select(app, Some(Sel::Service(producer.clone())));
                            }
                        });
                    });
                });
            }
            let candidates: Vec<String> = project
                .services
                .iter()
                .filter(|s| !t.producers.contains(&s.name))
                .map(|s| s.name.clone())
                .collect();
            if !candidates.is_empty() {
                let prompt = "+ Ajouter un producteur…".to_string();
                let mut options = vec![prompt.clone()];
                options.extend(candidates);
                if let Some(v) = choice(ui, ("topic-add-producer", &t.name), &options, &prompt)
                    && v != prompt
                {
                    app.edit(|p| {
                        if let Some(t) = p.topics.get_mut(index)
                            && !t.producers.contains(&v)
                        {
                            t.producers.push(v);
                        }
                    });
                }
            }
        },
    );

    separator(ui);
    super::domains::membership(app, ui, &t.name, true);

    separator(ui);
    section(
        ui,
        "Consommé par",
        "service",
        |_| {},
        |ui| {
            let consumers: Vec<&Service> = project
                .services
                .iter()
                .filter(|s| s.consumers.iter().any(|c| c.topic == t.name))
                .collect();
            if consumers.is_empty() {
                empty(
                    ui,
                    "Aucun service ne consomme ce topic : tirez une flèche du topic vers un service.",
                );
            }
            for s in consumers {
                if link(ui, &s.name).clicked() {
                    select(app, Some(Sel::Service(s.name.clone())));
                }
            }
        },
    );

    if danger_button(ui, "Supprimer le topic").clicked() {
        delete_topic(app, index);
        select(app, None);
    }
}
