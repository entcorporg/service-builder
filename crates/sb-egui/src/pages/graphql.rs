//! The GraphQL configurator of a service, a page of its own like the one of a route: on the left what the service
//! exposes (the types read from its tables and the mutations that replay its routes, or, for a gateway, its sources
//! and its root queries), on the right the schema it generates.

use std::cell::RefCell;
use std::collections::BTreeMap;

use eframe::egui::{
    self, Align, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Stroke, Ui, Vec2,
};
use sb_model::{
    BodyFormat, ColumnType, GraphqlArg, GraphqlBlock, GraphqlComputed, GraphqlComputedKind,
    GraphqlGuard, GraphqlRelation, GraphqlRoot, GraphqlRootSum, GraphqlSource, GraphqlSourceField,
    HttpMethod, Service, Severity,
};

use super::common::{choice, commit_entry, empty, field, icon_btn, link, unique};
use crate::app::{App, Page};
use crate::fonts::Weight;
use crate::icons::icon;
use crate::theme::*;
use crate::widgets;

#[derive(Default)]
pub struct GraphqlState {
    /// The service open.
    pub open: Option<String>,
}

/// Opens the configurator on a service.
pub fn open(app: &mut App, service: &str) {
    app.graphql.open = Some(service.to_string());
    app.page = Page::Graphql;
}

/// A change to the service, applied once the page is drawn.
type Edit = Box<dyn FnOnce(&mut Service)>;
type Edits = RefCell<Vec<Edit>>;

fn ed(edits: &Edits, change: impl FnOnce(&mut Service) + 'static) {
    edits.borrow_mut().push(Box::new(change));
}

// ---- small controls ----

fn small(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(SM).color(MUTED)).wrap());
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .bold()
            .extra_letter_spacing(0.9)
            .color(FAINT),
    );
}

fn sub(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(text).size(11.0).color(FAINT));
}

/// A control of a given width on a line of controls.
fn fixed<R>(ui: &mut Ui, w: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        Vec2::new(w, 30.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_width(w);
            add(ui)
        },
    )
    .inner
}

/// A text of a given width (`0`: what is left of the line, less `reserve`).
fn entry(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    value: &str,
    w: f32,
    reserve: f32,
    hint: &str,
) -> Option<String> {
    let w = if w > 0.0 {
        w
    } else {
        (ui.available_width() - reserve).max(60.0)
    };
    fixed(ui, w, |ui| commit_entry(ui, id, value, true, hint, true))
}

fn pick(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    options: &[String],
    now: &str,
    w: f32,
) -> Option<String> {
    fixed(ui, w, |ui| choice(ui, id, options, now))
}

/// A line of controls that share the width: the first ones are as wide as they ask, the trash is at the end.
fn line(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        add(ui);
    });
}

fn list_text(list: &[String]) -> String {
    list.join(", ")
}

fn list_of(text: &str) -> Vec<String> {
    text.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

/// `page=page, taille=size`.
fn map_text(map: &BTreeMap<String, String>) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn map_of(text: &str) -> BTreeMap<String, String> {
    text.split(',')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let (k, v) = (k.trim(), v.trim());
            (!k.is_empty()).then(|| (k.to_string(), v.to_string()))
        })
        .collect()
}

fn type_names() -> Vec<String> {
    [
        ColumnType::String,
        ColumnType::Uuid,
        ColumnType::Bool,
        ColumnType::Int32,
        ColumnType::Int64,
        ColumnType::Float,
        ColumnType::Double,
        ColumnType::Timestamp,
        ColumnType::Jsonb,
    ]
    .map(type_name)
    .to_vec()
}

fn type_name(ty: ColumnType) -> String {
    serde_json::to_value(ty)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn type_of(name: &str) -> Option<ColumnType> {
    serde_json::from_value(serde_json::Value::String(name.to_string())).ok()
}

fn some(text: String) -> Option<String> {
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

// ---- the page ----

pub fn page(app: &mut App, ui: &mut Ui) {
    egui::Panel::left("graphql-tree")
        .exact_size(crate::theme::side(ui, 228.0, 180.0))
        .resizable(false)
        .frame(
            Frame::new()
                .fill(PANEL)
                .inner_margin(Margin::symmetric(12, 14)),
        )
        .show(ui, |ui| {
            widgets::section_title(ui, "Structure");
            ui.add_space(14.0);
            ScrollArea::vertical().show(ui, |ui| super::palette::tree(app, ui));
        });
    egui::CentralPanel::no_frame().show(ui, |ui| draw(app, ui));
}

fn draw(app: &mut App, ui: &mut Ui) {
    let project = app.project();
    let found = app
        .graphql
        .open
        .as_deref()
        .and_then(|name| project.services.iter().position(|s| s.name == name))
        // Never a blank page: the first service that has a GraphQL API.
        .or_else(|| project.services.iter().position(|s| s.graphql));
    let Some(si) = found else {
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                empty(ui, "Aucun service n’expose de GraphQL.");
                if link(ui, "← Retour à l’architecture").clicked() {
                    app.page = Page::Architecture;
                }
            });
        });
        return;
    };
    let svc = project.services[si].clone();
    let edits: Edits = RefCell::new(vec![]);

    egui::Panel::top("graphql-head")
        .frame(
            Frame::new()
                .fill(PANEL)
                .inner_margin(Margin::symmetric(14, 10)),
        )
        .show_separator_line(true)
        .show(ui, |ui| header(app, ui, &svc, &edits));

    // ---- the problems of the GraphQL of this service ----
    let analysis = app.analysis();
    let base = format!("/services/{si}/graphql");
    let mine: Vec<_> = analysis
        .diagnostics
        .iter()
        .filter(|d| {
            d.path.starts_with(&base)
                || d.code.contains("GRAPHQL") && d.path.starts_with(&format!("/services/{si}/"))
        })
        .collect();
    if !mine.is_empty() {
        egui::Panel::top("graphql-problems")
            .frame(
                Frame::new()
                    .fill(alpha(ERR, 15))
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 3.0;
                for d in mine {
                    let bad = d.severity == Severity::Error;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add(icon(
                            if bad { "error" } else { "warn" },
                            13.0,
                            if bad { ERR } else { WARN },
                        ));
                        ui.label(RichText::new(&d.code).font(mono(SM)).color(MUTED));
                        ui.label(RichText::new(&d.message).size(SM).color(if bad {
                            hex(0xffc9d0)
                        } else {
                            WARN
                        }));
                        ui.label(
                            RichText::new(crate::locate::place(&project, &d.path).text())
                                .size(SM)
                                .color(FAINT),
                        );
                    });
                }
            });
    }

    let frame = || {
        Frame::new().inner_margin(Margin {
            left: 18,
            right: 18,
            top: 16,
            bottom: 40,
        })
    };
    let half = (ui.available_width() / 2.0).floor();
    egui::Panel::left("graphql-config")
        .exact_size(half)
        .resizable(false)
        .frame(Frame::new())
        .show_separator_line(true)
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("graphql-config-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.0;
                        config(app, ui, &svc, &edits);
                    });
                });
        });
    egui::CentralPanel::no_frame().show(ui, |ui| {
        ScrollArea::vertical()
            .id_salt("graphql-schema-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 10.0;
                    schema(app, ui, &svc);
                });
            });
    });

    let edits = edits.into_inner();
    if !edits.is_empty() {
        let name = svc.name.clone();
        app.edit(move |p| {
            if let Some(s) = p.services.iter_mut().find(|s| s.name == name) {
                for change in edits {
                    change(s);
                }
            }
        });
    }
}

fn labelled(ui: &mut Ui, label: &str, w: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        Vec2::new(w, 44.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_width(w);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(label.to_uppercase())
                        .size(10.0)
                        .extra_letter_spacing(0.6)
                        .color(FAINT),
                );
                add(ui);
            });
        },
    );
}

fn header(app: &mut App, ui: &mut Ui, svc: &Service, edits: &Edits) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let back = ui.add(
            egui::Button::image_and_text(
                icon("right", 14.0, TEXT).rotate(std::f32::consts::PI, Vec2::splat(0.5)),
                "Architecture",
            )
            .fill(PANEL2)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(8)),
        );
        if back.clicked() {
            app.page = Page::Architecture;
        }
        ui.add(icon("service", 14.0, MUTED));
        ui.label(RichText::new(&svc.name).color(MUTED));
        ui.label(RichText::new("GraphQL").font(bold(BASE)).color(TEXT));
        if let Some(on) = widgets::check(ui, svc.graphql, "Exposé") {
            ed(edits, move |s| s.graphql = on);
        }
        if !svc.graphql {
            return;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            labelled(ui, "Claim du tenant", 150.0, |ui| {
                if let Some(v) = commit_entry(
                    ui,
                    ("gql-tenant", &svc.name),
                    svc.graphql_tenant_claim.as_deref().unwrap_or(""),
                    true,
                    "tenantId",
                    true,
                ) {
                    ed(edits, move |s| s.graphql_tenant_claim = some(v));
                }
            });
            labelled(ui, "Chemin", 170.0, |ui| {
                if let Some(v) = commit_entry(
                    ui,
                    ("gql-path", &svc.name),
                    svc.graphql_path.as_deref().unwrap_or("/graphql"),
                    true,
                    "/graphql",
                    true,
                ) {
                    ed(edits, move |s| {
                        s.graphql_path = some(v).filter(|v| v != "/graphql");
                    });
                }
            });
        });
    });
}

// ---- the left column ----

fn config(app: &mut App, ui: &mut Ui, svc: &Service, edits: &Edits) {
    heading(ui, "Configuration");
    if !svc.graphql {
        small(
            ui,
            "Ce service n’expose pas de GraphQL. Exposé, il écrit son schéma dans contracts/graphql et sert POST /graphql : \
             lecture de ses tables (par clé et en connexions paginées) et une mutation par route d’écriture, avec le même \
             cookie, le même tenant et les mêmes erreurs. Sans table, c’est une passerelle : elle lit les API REST \
             d’autres services (ses sources) et les sert en un seul graphe.",
        );
        if widgets::primary(ui, "plus", "Exposer en GraphQL", true).clicked() {
            ed(edits, |s| s.graphql = true);
        }
        return;
    }
    // A gateway reads other services; a service with tables reads its own database.
    let gateway = svc.tables.is_empty();
    if gateway {
        small(
            ui,
            "Passerelle : ce service n’a pas de table, il lit les API REST d’autres services (les sources) et les sert en un \
             seul graphe. Le cookie access_token de l’appelant est transmis, chaque service derrière applique ses contrôles.",
        );
    } else {
        small(
            ui,
            "Chaque table est un type : lecture par clé et en connexions paginées, relations tirées des clés étrangères. \
             Chaque route d’écriture est une mutation qui rejoue la route.",
        );
        tables(ui, svc, edits);
    }
    // A gateway is its sources first; the mutations of its own routes come after.
    if !gateway {
        mutations(ui, svc, edits);
    }
    if gateway || !svc.graphql_sources.is_empty() || !svc.graphql_roots.is_empty() {
        sources(app, ui, svc, edits);
        roots(app, ui, svc, edits);
        heading(ui, "En-têtes transmis");
        small(
            ui,
            "En-têtes de la requête du client recopiés vers chaque appel aux services derrière, séparés par des virgules.",
        );
        if let Some(v) = entry(
            ui,
            ("gql-forward", &svc.name),
            &list_text(&svc.graphql_forward_headers),
            0.0,
            0.0,
            "X-Frontend-ID",
        ) {
            ed(edits, move |s| s.graphql_forward_headers = list_of(&v));
        }
    }
    if gateway {
        mutations(ui, svc, edits);
    }
}

/// A row: a name on the left, its roles on the right.
fn roles_row(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    tag: Option<(&str, egui::Color32)>,
    name: &str,
    roles: &str,
) -> Option<String> {
    let mut out = None;
    line(ui, |ui| {
        let w = (ui.available_width() * 0.5).floor();
        fixed(ui, w, |ui| {
            if let Some((text, color)) = tag {
                Frame::new()
                    .fill(alpha(color, 41))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(5, 1))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).size(9.0).bold().color(color));
                    });
            }
            ui.add(egui::Label::new(RichText::new(name).font(mono(SM))).truncate());
        });
        out = entry(ui, id, roles, 0.0, 0.0, "rôles : tous");
    });
    out
}

fn tables(ui: &mut Ui, svc: &Service, edits: &Edits) {
    heading(ui, "Types lus des tables");
    small(
        ui,
        "Rôles (claims roles ou role du jeton) autorisés à lire le type, séparés par des virgules. Vide : tout appelant connecté.",
    );
    for (i, t) in svc.tables.iter().enumerate() {
        let name = sb_model::names::pascal(&t.name);
        if let Some(v) = roles_row(
            ui,
            ("gql-table-roles", &svc.name, i),
            None,
            &format!("{name}  ({})", t.name),
            &list_text(&t.graphql_roles),
        ) {
            ed(edits, move |s| {
                if let Some(t) = s.tables.get_mut(i) {
                    t.graphql_roles = list_of(&v);
                }
            });
        }
    }
}

fn mutations(ui: &mut Ui, svc: &Service, edits: &Edits) {
    let writes: Vec<_> = svc
        .routes
        .iter()
        .filter(|r| r.method != HttpMethod::Get && r.body_format != BodyFormat::Csv)
        .collect();
    heading(ui, "Mutations");
    if writes.is_empty() {
        small(
            ui,
            "Aucune : chaque route POST, PUT, PATCH ou DELETE du service devient une mutation du même nom.",
        );
        return;
    }
    small(
        ui,
        "Une par route d’écriture : elle rejoue la route avec le cookie de l’appelant. Rôles autorisés à l’appeler, séparés \
         par des virgules (vide : tout appelant connecté) ; un refus répond ACCES_REFUSE avant que la route soit jouée.",
    );
    for r in writes {
        let now = svc
            .graphql_mutation_roles
            .get(&r.name)
            .map(|v| list_text(v))
            .unwrap_or_default();
        let color = match r.method {
            HttpMethod::Delete => ERR,
            HttpMethod::Put | HttpMethod::Patch => SERVICE,
            _ => TOPIC,
        };
        if let Some(v) = roles_row(
            ui,
            ("gql-mutation-roles", &svc.name, &r.name),
            Some((r.method.as_str(), color)),
            &format!("{}  {}", r.name, r.path),
            &now,
        ) {
            let name = r.name.clone();
            ed(edits, move |s| {
                let list = list_of(&v);
                if list.is_empty() {
                    s.graphql_mutation_roles.remove(&name);
                } else {
                    s.graphql_mutation_roles.insert(name, list);
                }
            });
        }
    }
}

fn sources(app: &mut App, ui: &mut Ui, svc: &Service, edits: &Edits) {
    heading(ui, "Sources");
    small(
        ui,
        "Un type du graphe lu d’une API REST : GET <chemin> répond les lignes (un tableau JSON, ou un objet dont items en est \
         un), GET <chemin>/<clé> en répond une.",
    );
    let names: Vec<String> = svc.graphql_sources.iter().map(|s| s.name.clone()).collect();
    for (i, src) in svc.graphql_sources.iter().enumerate() {
        let summary = format!("{} · {} champ(s)", src.path, src.fields.len());
        super::common::card(
            app,
            ui,
            &format!("gql-source:{}:{i}", svc.name),
            Some(SERVICE),
            &src.name,
            &summary,
            |_, ui| {
                if icon_btn(ui, "trash", "Supprimer la source", true).clicked() {
                    ed(edits, move |s| {
                        if i < s.graphql_sources.len() {
                            s.graphql_sources.remove(i);
                        }
                    });
                }
            },
            |_, ui| source(ui, &svc.name, i, src, &names, edits),
        );
    }
    if widgets::add_row(ui, "Ajouter une source").clicked() {
        ed(edits, |s| {
            let taken: Vec<&str> = s.graphql_sources.iter().map(|x| x.name.as_str()).collect();
            let name = unique("Source", &taken);
            s.graphql_sources.push(GraphqlSource {
                name,
                base_url_env: "SERVICE_URL".into(),
                path: "/items".into(),
                fields: vec![GraphqlSourceField {
                    name: "id".into(),
                    ty: ColumnType::Uuid,
                    nullable: false,
                    values: BTreeMap::new(),
                }],
                key: Some("id".into()),
                relations: vec![],
                computed: vec![],
                roles: vec![],
            });
        });
    }
}

/// Applies a change to the source `i`.
fn on_source(edits: &Edits, i: usize, change: impl FnOnce(&mut GraphqlSource) + 'static) {
    ed(edits, move |s| {
        if let Some(src) = s.graphql_sources.get_mut(i) {
            change(src);
        }
    });
}

fn source(
    ui: &mut Ui,
    sname: &str,
    i: usize,
    src: &GraphqlSource,
    names: &[String],
    edits: &Edits,
) {
    let id = ("gql-source", sname, i);
    if let Some(v) = field(
        ui,
        "Type",
        "Nom du type GraphQL (PascalCase), unique dans le service.",
        |ui| commit_entry(ui, (id, "name"), &src.name, true, "Article", false),
    ) {
        on_source(edits, i, move |s| s.name = v);
    }
    if let Some(v) = field(
        ui,
        "URL dans",
        "Variable d’environnement qui porte l’URL de base du service derrière.",
        |ui| commit_entry(ui, (id, "env"), &src.base_url_env, true, "STOCK_URL", false),
    ) {
        on_source(edits, i, move |s| s.base_url_env = v);
    }
    if let Some(v) = field(
        ui,
        "Chemin",
        "Chemin de la collection, commençant par /.",
        |ui| commit_entry(ui, (id, "path"), &src.path, true, "/articles", false),
    ) {
        on_source(edits, i, move |s| s.path = v);
    }
    let mut keys = vec!["—".to_string()];
    keys.extend(src.fields.iter().map(|f| f.name.clone()));
    if let Some(v) = field(
        ui,
        "Clé",
        "Champ qui identifie une ligne : ajoute la requête <type>(<clé>: ID!), lue à GET <chemin>/<clé>.",
        |ui| choice(ui, (id, "key"), &keys, src.key.as_deref().unwrap_or("—")),
    ) {
        on_source(edits, i, move |s| s.key = Some(v).filter(|v| v != "—"));
    }
    if let Some(v) = field(
        ui,
        "Rôles",
        "Rôles autorisés à lire ce type, séparés par des virgules. Vide : tout appelant connecté.",
        |ui| {
            commit_entry(
                ui,
                (id, "roles"),
                &list_text(&src.roles),
                true,
                "tous",
                true,
            )
        },
    ) {
        on_source(edits, i, move |s| s.roles = list_of(&v));
    }

    // ---- fields ----
    sub(
        ui,
        "Champs (propriétés JSON de la réponse) : nom, type, nul possible, valeurs d’énumération (amont=NOM)",
    );
    let types = type_names();
    for (fi, f) in src.fields.iter().enumerate() {
        line(ui, |ui| {
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "f-name", fi),
                &f.name,
                (w * 0.30).floor(),
                0.0,
                "nom",
            ) {
                on_source(edits, i, move |s| s.fields[fi].name = v);
            }
            if let Some(v) = pick(ui, (id, "f-type", fi), &types, &type_name(f.ty), 104.0) {
                on_source(edits, i, move |s| {
                    if let Some(ty) = type_of(&v) {
                        s.fields[fi].ty = ty;
                    }
                });
            }
            if let Some(on) = widgets::check(ui, f.nullable, "nul") {
                on_source(edits, i, move |s| s.fields[fi].nullable = on);
            }
            if let Some(v) = entry(
                ui,
                (id, "f-values", fi),
                &map_text(&f.values),
                0.0,
                32.0,
                "entree=ENTREE",
            ) {
                on_source(edits, i, move |s| s.fields[fi].values = map_of(&v));
            }
            if icon_btn(ui, "trash", "Supprimer le champ", true).clicked() {
                on_source(edits, i, move |s| {
                    s.fields.remove(fi);
                });
            }
        });
    }
    if link(ui, "+ Ajouter un champ").clicked() {
        on_source(edits, i, |s| {
            let taken: Vec<&str> = s.fields.iter().map(|f| f.name.as_str()).collect();
            let name = unique("champ", &taken);
            s.fields.push(GraphqlSourceField {
                name,
                ty: ColumnType::String,
                nullable: false,
                values: BTreeMap::new(),
            });
        });
    }

    // ---- relations ----
    sub(
        ui,
        "Relations : champ → source cible, où cible.champ = ce champ ; liste ; paramètre de lot ; paramètres fixes",
    );
    let own: Vec<String> = src.fields.iter().map(|f| f.name.clone()).collect();
    for (ri, r) in src.relations.iter().enumerate() {
        line(ui, |ui| {
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "r-field", ri),
                &r.field,
                (w * 0.24).floor(),
                0.0,
                "champ",
            ) {
                on_source(edits, i, move |s| s.relations[ri].field = v);
            }
            if let Some(v) = pick(
                ui,
                (id, "r-target", ri),
                names,
                &r.target,
                (w * 0.24).floor(),
            ) {
                on_source(edits, i, move |s| s.relations[ri].target = v);
            }
            if let Some(v) = entry(
                ui,
                (id, "r-tfield", ri),
                &r.target_field,
                (w * 0.2).floor(),
                0.0,
                "champ cible",
            ) {
                on_source(edits, i, move |s| s.relations[ri].target_field = v);
            }
            ui.label(RichText::new("=").color(FAINT));
            if let Some(v) = pick(
                ui,
                (id, "r-via", ri),
                &own,
                &r.via,
                (ui.available_width() - 32.0).max(60.0),
            ) {
                on_source(edits, i, move |s| s.relations[ri].via = v);
            }
            if icon_btn(ui, "trash", "Supprimer la relation", true).clicked() {
                on_source(edits, i, move |s| {
                    s.relations.remove(ri);
                });
            }
        });
        line(ui, |ui| {
            ui.add_space(14.0);
            if let Some(on) = widgets::check(ui, r.many, "liste") {
                on_source(edits, i, move |s| s.relations[ri].many = on);
            }
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "r-batch", ri),
                r.batch_param.as_deref().unwrap_or(""),
                (w * 0.35).floor(),
                0.0,
                "paramètre de lot (ids)",
            ) {
                on_source(edits, i, move |s| s.relations[ri].batch_param = some(v));
            }
            if let Some(v) = entry(
                ui,
                (id, "r-fixed", ri),
                &map_text(&r.fixed_params),
                0.0,
                0.0,
                "archive=tous",
            ) {
                on_source(edits, i, move |s| s.relations[ri].fixed_params = map_of(&v));
            }
        });
    }
    if link(ui, "+ Ajouter une relation").clicked() {
        let target = names.first().cloned().unwrap_or_default();
        let via = own.first().cloned().unwrap_or_default();
        on_source(edits, i, move |s| {
            let taken: Vec<&str> = s.relations.iter().map(|r| r.field.as_str()).collect();
            let field = unique("relation", &taken);
            s.relations.push(GraphqlRelation {
                field,
                target,
                via,
                target_field: "id".into(),
                many: false,
                batch_param: None,
                fixed_params: BTreeMap::new(),
            });
        });
    }

    // ---- computed fields ----
    sub(ui, "Champs calculés : nom, calcul, opérandes");
    let kinds: Vec<String> = ["produit", "ratio", "somme", "jours restants"]
        .map(String::from)
        .to_vec();
    for (ci, c) in src.computed.iter().enumerate() {
        line(ui, |ui| {
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "c-name", ci),
                &c.name,
                (w * 0.26).floor(),
                0.0,
                "nom",
            ) {
                on_source(edits, i, move |s| s.computed[ci].name = v);
            }
            let (now, operands, hint) = match &c.kind {
                GraphqlComputedKind::Product { fields } => {
                    ("produit", list_text(fields), "champ, champ")
                }
                GraphqlComputedKind::Ratio {
                    numerator,
                    denominator,
                } => (
                    "ratio",
                    format!("{numerator}, {denominator}"),
                    "numérateur, dénominateur",
                ),
                GraphqlComputedKind::Sum {
                    relation,
                    field,
                    times,
                } => (
                    "somme",
                    list_text(
                        &[Some(relation.clone()), Some(field.clone()), times.clone()]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>(),
                    ),
                    "relation, champ, [fois]",
                ),
                GraphqlComputedKind::DaysUntil { field } => {
                    ("jours restants", field.clone(), "champ date")
                }
            };
            let picked = pick(ui, (id, "c-kind", ci), &kinds, now, 124.0);
            let typed = entry(ui, (id, "c-operands", ci), &operands, 0.0, 32.0, hint);
            // The operands are read as the calculation picked wants them.
            if picked.is_some() || typed.is_some() {
                let kind = picked.unwrap_or_else(|| now.to_string());
                let words = list_of(&typed.unwrap_or(operands));
                let word = move |n: usize| words.get(n).cloned().unwrap_or_default();
                let all = list_of(&list_text(&(0..8).map(&word).collect::<Vec<_>>()));
                let next = match kind.as_str() {
                    "produit" => GraphqlComputedKind::Product { fields: all },
                    "ratio" => GraphqlComputedKind::Ratio {
                        numerator: word(0),
                        denominator: word(1),
                    },
                    "somme" => GraphqlComputedKind::Sum {
                        relation: word(0),
                        field: word(1),
                        times: some(word(2)),
                    },
                    _ => GraphqlComputedKind::DaysUntil { field: word(0) },
                };
                on_source(edits, i, move |s| s.computed[ci].kind = next);
            }
            if icon_btn(ui, "trash", "Supprimer le champ calculé", true).clicked() {
                on_source(edits, i, move |s| {
                    s.computed.remove(ci);
                });
            }
        });
    }
    if link(ui, "+ Ajouter un champ calculé").clicked() {
        on_source(edits, i, |s| {
            let taken: Vec<&str> = s.computed.iter().map(|c| c.name.as_str()).collect();
            let name = unique("calcul", &taken);
            s.computed.push(GraphqlComputed {
                name,
                kind: GraphqlComputedKind::Product { fields: vec![] },
            });
        });
    }
}

fn roots(app: &mut App, ui: &mut Ui, svc: &Service, edits: &Edits) {
    heading(ui, "Requêtes racines");
    small(
        ui,
        "Un champ de Query qui prend des arguments et répond plusieurs blocs d’un coup, chacun lu d’une source. Un bloc qui \
         échoue vaut null avec sa propre erreur, les autres sont répondus.",
    );
    let names: Vec<String> = svc.graphql_sources.iter().map(|s| s.name.clone()).collect();
    for (i, root) in svc.graphql_roots.iter().enumerate() {
        let summary = format!(
            "{} argument(s) · {} bloc(s)",
            root.args.len(),
            root.blocks.len()
        );
        super::common::card(
            app,
            ui,
            &format!("gql-root:{}:{i}", svc.name),
            Some(TOPIC),
            &root.name,
            &summary,
            |_, ui| {
                if icon_btn(ui, "trash", "Supprimer la requête", true).clicked() {
                    ed(edits, move |s| {
                        if i < s.graphql_roots.len() {
                            s.graphql_roots.remove(i);
                        }
                    });
                }
            },
            |_, ui| root_body(ui, &svc.name, i, root, &names, edits),
        );
    }
    if widgets::add_row(ui, "Ajouter une requête racine").clicked() {
        ed(edits, |s| {
            let taken: Vec<&str> = s.graphql_roots.iter().map(|x| x.name.as_str()).collect();
            let name = unique("requete", &taken);
            s.graphql_roots.push(GraphqlRoot {
                name,
                args: vec![],
                guard: None,
                blocks: vec![],
                sums: vec![],
            });
        });
    }
}

fn on_root(edits: &Edits, i: usize, change: impl FnOnce(&mut GraphqlRoot) + 'static) {
    ed(edits, move |s| {
        if let Some(root) = s.graphql_roots.get_mut(i) {
            change(root);
        }
    });
}

fn root_body(
    ui: &mut Ui,
    sname: &str,
    i: usize,
    root: &GraphqlRoot,
    names: &[String],
    edits: &Edits,
) {
    let id = ("gql-root", sname, i);
    if let Some(v) = field(ui, "Champ", "Nom du champ de Query (camelCase).", |ui| {
        commit_entry(ui, (id, "name"), &root.name, true, "tableauDeBord", false)
    }) {
        on_root(edits, i, move |r| r.name = v);
    }

    // ---- arguments ----
    sub(
        ui,
        "Arguments : nom, type, valeur par défaut, optionnel (sans défaut : le paramètre n’est pas envoyé)",
    );
    let types = type_names();
    for (ai, a) in root.args.iter().enumerate() {
        line(ui, |ui| {
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "a-name", ai),
                &a.name,
                (w * 0.3).floor(),
                0.0,
                "nom",
            ) {
                on_root(edits, i, move |r| r.args[ai].name = v);
            }
            if let Some(v) = pick(ui, (id, "a-type", ai), &types, &type_name(a.ty), 104.0) {
                on_root(edits, i, move |r| {
                    if let Some(ty) = type_of(&v) {
                        r.args[ai].ty = ty;
                    }
                });
            }
            if let Some(on) = widgets::check(ui, a.optional, "optionnel") {
                on_root(edits, i, move |r| r.args[ai].optional = on);
            }
            if let Some(v) = entry(
                ui,
                (id, "a-default", ai),
                a.default.as_deref().unwrap_or(""),
                0.0,
                32.0,
                "défaut",
            ) {
                on_root(edits, i, move |r| r.args[ai].default = some(v));
            }
            if icon_btn(ui, "trash", "Supprimer l’argument", true).clicked() {
                on_root(edits, i, move |r| {
                    r.args.remove(ai);
                });
            }
        });
    }
    if link(ui, "+ Ajouter un argument").clicked() {
        on_root(edits, i, |r| {
            let taken: Vec<&str> = r.args.iter().map(|a| a.name.as_str()).collect();
            let name = unique("arg", &taken);
            r.args.push(GraphqlArg {
                name,
                ty: ColumnType::String,
                default: None,
                optional: false,
            });
        });
    }

    // ---- guard ----
    sub(
        ui,
        "Garde : lue avant tout ; un refus ou un 404 arrête la requête entière",
    );
    line(ui, |ui| {
        let mut options = vec!["—".to_string()];
        options.extend(names.iter().cloned());
        let now = root.guard.as_ref().map_or("—", |g| g.source.as_str());
        let w = ui.available_width();
        if let Some(v) = pick(ui, (id, "g-source"), &options, now, (w * 0.35).floor()) {
            on_root(edits, i, move |r| {
                r.guard = (v != "—").then(|| GraphqlGuard {
                    source: v,
                    path: r.guard.as_ref().map_or("/".into(), |g| g.path.clone()),
                });
            });
        }
        if let Some(g) = &root.guard
            && let Some(v) = entry(ui, (id, "g-path"), &g.path, 0.0, 0.0, "/entrepots/{id}")
        {
            on_root(edits, i, move |r| {
                if let Some(g) = r.guard.as_mut() {
                    g.path = v;
                }
            });
        }
    });

    // ---- blocks ----
    sub(
        ui,
        "Blocs : champ, source, liste ; chemin propre ({arg}) ; paramètres (param=argument) ; paramètres fixes",
    );
    for (bi, b) in root.blocks.iter().enumerate() {
        line(ui, |ui| {
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "b-field", bi),
                &b.field,
                (w * 0.34).floor(),
                0.0,
                "champ",
            ) {
                on_root(edits, i, move |r| r.blocks[bi].field = v);
            }
            if let Some(v) = pick(
                ui,
                (id, "b-source", bi),
                names,
                &b.source,
                (w * 0.34).floor(),
            ) {
                on_root(edits, i, move |r| r.blocks[bi].source = v);
            }
            if let Some(on) = widgets::check(ui, b.many, "liste") {
                on_root(edits, i, move |r| r.blocks[bi].many = on);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "trash", "Supprimer le bloc", true).clicked() {
                    on_root(edits, i, move |r| {
                        r.blocks.remove(bi);
                    });
                }
            });
        });
        line(ui, |ui| {
            ui.add_space(14.0);
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "b-path", bi),
                b.path.as_deref().unwrap_or(""),
                (w * 0.32).floor(),
                0.0,
                "chemin propre",
            ) {
                on_root(edits, i, move |r| r.blocks[bi].path = some(v));
            }
            if let Some(v) = entry(
                ui,
                (id, "b-params", bi),
                &map_text(&b.params),
                (w * 0.34).floor(),
                0.0,
                "page=page",
            ) {
                on_root(edits, i, move |r| r.blocks[bi].params = map_of(&v));
            }
            if let Some(v) = entry(
                ui,
                (id, "b-fixed", bi),
                &map_text(&b.fixed_params),
                0.0,
                0.0,
                "archive=tous",
            ) {
                on_root(edits, i, move |r| r.blocks[bi].fixed_params = map_of(&v));
            }
        });
    }
    if link(ui, "+ Ajouter un bloc").clicked() {
        let source = names.first().cloned().unwrap_or_default();
        on_root(edits, i, move |r| {
            let taken: Vec<&str> = r.blocks.iter().map(|b| b.field.as_str()).collect();
            let field = unique("bloc", &taken);
            r.blocks.push(GraphqlBlock {
                field,
                source,
                many: true,
                params: BTreeMap::new(),
                fixed_params: BTreeMap::new(),
                path: None,
            });
        });
    }

    // ---- totals ----
    sub(
        ui,
        "Totaux sur un bloc liste : nom, bloc, champ (vide : compte les lignes), fois",
    );
    let blocks: Vec<String> = root.blocks.iter().map(|b| b.field.clone()).collect();
    for (ti, t) in root.sums.iter().enumerate() {
        line(ui, |ui| {
            let w = ui.available_width();
            if let Some(v) = entry(
                ui,
                (id, "s-name", ti),
                &t.name,
                (w * 0.26).floor(),
                0.0,
                "nom",
            ) {
                on_root(edits, i, move |r| r.sums[ti].name = v);
            }
            if let Some(v) = pick(
                ui,
                (id, "s-block", ti),
                &blocks,
                &t.block,
                (w * 0.26).floor(),
            ) {
                on_root(edits, i, move |r| r.sums[ti].block = v);
            }
            if let Some(v) = entry(
                ui,
                (id, "s-field", ti),
                &t.field,
                (w * 0.2).floor(),
                0.0,
                "champ",
            ) {
                on_root(edits, i, move |r| r.sums[ti].field = v.trim().to_string());
            }
            if let Some(v) = entry(
                ui,
                (id, "s-times", ti),
                t.times.as_deref().unwrap_or(""),
                0.0,
                32.0,
                "fois",
            ) {
                on_root(edits, i, move |r| r.sums[ti].times = some(v));
            }
            if icon_btn(ui, "trash", "Supprimer le total", true).clicked() {
                on_root(edits, i, move |r| {
                    r.sums.remove(ti);
                });
            }
        });
    }
    if link(ui, "+ Ajouter un total").clicked() {
        let block = blocks.first().cloned().unwrap_or_default();
        on_root(edits, i, move |r| {
            let taken: Vec<&str> = r.sums.iter().map(|t| t.name.as_str()).collect();
            let name = unique("total", &taken);
            r.sums.push(GraphqlRootSum {
                name,
                block,
                field: String::new(),
                times: None,
            });
        });
    }
}

// ---- the right column: what is generated ----

fn schema(app: &mut App, ui: &mut Ui, svc: &Service) {
    heading(ui, "Schéma généré");
    if !svc.graphql {
        small(
            ui,
            "Rien n’est généré tant que le service n’expose pas de GraphQL.",
        );
        return;
    }
    let analysis = app.analysis();
    let path = format!(
        "contracts/graphql/{}.graphql",
        sb_model::names::snake(&svc.name)
    );
    let file = analysis.files.iter().find(|f| f.path == path);
    Frame::new()
        .fill(CODE_BG)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            Frame::new()
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new("POST").size(9.0).bold().color(TOPIC));
                        ui.label(
                            RichText::new(svc.graphql_path.as_deref().unwrap_or("/graphql"))
                                .font(mono(SM)),
                        );
                        ui.label(RichText::new(&path).font(mono(XS + 1.0)).color(FAINT));
                        if let Some(file) = file {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if widgets::ghost(ui, "copy", "Copier", "").clicked() {
                                    ui.ctx().copy_text(file.content.clone());
                                }
                            });
                        }
                    });
                });
            let rect = ui.min_rect();
            ui.painter()
                .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, BORDER));
            Frame::new()
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match file {
                        Some(file) => {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&file.content)
                                        .font(mono(SM))
                                        .line_height(Some(18.0))
                                        .color(hex(0x9be3b4)),
                                )
                                .selectable(true)
                                .wrap(),
                            );
                        }
                        None => small(
                            ui,
                            "Le schéma s’affiche quand le projet n’a plus d’erreur (voir les problèmes en bas de la fenêtre).",
                        ),
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_maps_are_typed_as_text() {
        assert_eq!(
            list_of(" admin, , gestionnaire "),
            ["admin", "gestionnaire"]
        );
        let map = map_of("page=page, taille = size, sans, =x");
        assert_eq!(map_text(&map), "page=page, taille=size");
        assert_eq!(
            type_of(&type_name(ColumnType::Int64)),
            Some(ColumnType::Int64)
        );
        assert!(type_names().iter().all(|n| type_of(n).is_some()));
    }
}
