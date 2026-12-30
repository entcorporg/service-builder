//! The schemas (events, proto, API) in the inspector of the Architecture page, as in the web version: three
//! blocks, one card per schema, and its fields edited in place.

use eframe::egui::{self, Frame, Margin, RichText, Stroke, Ui, Vec2};
use sb_app::rename;
use sb_model::names::{is_pascal_ident, is_snake_ident, pascal};
use sb_model::{
    Field, FieldType, KnownList, Message, MessageKind, Normalize, Project, RequestSource, Rule,
};

use super::canvas::{Sel, select};
use super::common::{
    add_message, card, choice, commit_entry, empty, field, icon_btn, link, number, section,
    separator, unique,
};
use super::editors::{SCALARS, type_name};
use super::inspector::add_button;
use crate::app::App;
use crate::theme::*;
use crate::widgets;

const KINDS: [MessageKind; 3] = [MessageKind::Event, MessageKind::Proto, MessageKind::Api];

fn title(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Event => "Événements",
        MessageKind::Proto => "Proto (gRPC)",
        MessageKind::Api => "API",
        MessageKind::Row => "Lignes de table",
    }
}

fn one(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Event => "Événement",
        MessageKind::Proto => "Proto",
        MessageKind::Api => "API",
        MessageKind::Row => "Ligne",
    }
}

fn hint(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Event => "Charge utile d’un topic Kafka",
        MessageKind::Proto => "Requêtes, réponses gRPC et types partagés",
        MessageKind::Api => "Corps, paramètres et réponses des routes HTTP",
        MessageKind::Row => "Ligne d’une table",
    }
}

fn base_name(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Event => "NewEvent",
        MessageKind::Proto => "NewMessage",
        MessageKind::Api => "NewApiSchema",
        MessageKind::Row => "NewRow",
    }
}

fn card_id(name: &str) -> String {
    format!("msg:{name}")
}

/// Selects the message of this name in the inspector (opening its card).
pub fn open_message(app: &mut App, name: &str) {
    app.open.insert(card_id(name));
    select(app, Some(Sel::Messages(name.to_string())));
}

fn message_mut<'a>(p: &'a mut Project, name: &str) -> Option<&'a mut Message> {
    p.messages.iter_mut().find(|m| m.name == name)
}

/// The types a field of a schema of this kind can have: API schemas travel as JSON, which has no bytes or timestamp.
fn type_options(p: &Project, kind: MessageKind, list: bool) -> Vec<String> {
    let api = kind == MessageKind::Api;
    let mut options: Vec<String> = SCALARS
        .iter()
        .map(|(n, _)| (*n).to_string())
        .filter(|n| !api || (n != "bytes" && n != "timestamp"))
        .collect();
    options.extend(
        p.messages
            .iter()
            // In an API schema only a list holds objects: a plain field is a plain value.
            .filter(|m| (m.kind == MessageKind::Api) == api && (!api || list))
            .map(|m| m.name.clone()),
    );
    // Declaring the elements under the field is for lists only.
    if api && list {
        options.push(NEW_OBJECT.to_string());
    }
    options
}

/// The entry of the type list of a list field (`[]`) that makes a new API schema for its elements: their fields are
/// then declared under the field.
const NEW_OBJECT: &str = "+ nouveaux éléments…";

const SOURCE_BODY: &str = "Corps / query";
const SOURCE_HEADER: &str = "En-tête";
const SOURCE_COOKIE: &str = "Cookie";
const SOURCE_RAW: &str = "Corps brut";

/// How deep nested schemas are shown under their field.
const MAX_DEPTH: usize = 4;

/// The name of the schema made for the objects of a field: `PlaceOrderBody` + `items` → `PlaceOrderBodyItem`.
fn object_name(p: &Project, message: &str, f: &Field) -> String {
    let mut part = pascal(&f.name);
    if f.repeated && part.len() > 1 && part.ends_with('s') {
        part.pop();
    }
    let taken: Vec<&str> = p.messages.iter().map(|m| m.name.as_str()).collect();
    unique(&format!("{message}{part}"), &taken)
}

/// Whether a route that receives the schema has the field in its path.
fn in_path(p: &Project, message: &str, field: &str) -> bool {
    let param = format!("{{{field}}}");
    p.services
        .iter()
        .flat_map(|s| &s.routes)
        .any(|r| r.request == message && r.path.contains(&param))
}

fn parse_type(name: &str) -> FieldType {
    super::editors::type_by_name(name)
}

fn next_tag(m: &Message) -> u32 {
    m.fields
        .iter()
        .enumerate()
        .map(|(i, f)| f.tag.unwrap_or(i as u32 + 1))
        .max()
        .unwrap_or(0)
        + 1
}

/// A change of the rules of a field.
type RulesChange = Box<dyn FnOnce(&mut Field)>;

/// A bound of a `range` as it is typed: `1`, `0.5`, `0,5`.
fn bound(text: &str) -> Option<serde_json::Number> {
    serde_json::from_str(&text.trim().replace(',', ".")).ok()
}

/// The rules a field can start with, by the name the list shows.
fn starting_rules(ty: &FieldType) -> Vec<(&'static str, Rule)> {
    [
        ("Longueur", Rule::Length { min: 1, max: 128 }),
        ("E-mail", Rule::Email),
        ("SIREN", Rule::Siren),
        ("SIRET", Rule::Siret),
        ("N° de TVA", Rule::VatNumber),
        (
            "Date",
            Rule::Date {
                min: None,
                max: None,
            },
        ),
        (
            "Liste de valeurs",
            Rule::OneOf {
                values: vec!["valeur".into()],
                list: None,
            },
        ),
        (
            "Bornes",
            Rule::Range {
                min: Some(0.into()),
                max: None,
                exclusive_min: false,
                exclusive_max: false,
                max_decimals: None,
            },
        ),
        (
            "Motif",
            Rule::Pattern {
                pattern: "[A-Z0-9]+".into(),
            },
        ),
        ("Code-barres (GTIN)", Rule::Gtin),
    ]
    .into_iter()
    .filter(|(_, r)| r.applies_to(ty))
    .collect()
}

const NORMALIZED: [(&str, Normalize); 3] = [
    ("sans espaces autour", Normalize::Trim),
    ("en majuscules", Normalize::Upper),
    ("en minuscules", Normalize::Lower),
];

fn is_text(ty: &FieldType) -> bool {
    matches!(ty, FieldType::String | FieldType::Uuid)
}

/// The schemas in the inspector: a block per kind, a card per schema.
pub fn messages(app: &mut App, ui: &mut Ui) {
    let project = app.project();
    for (n, kind) in KINDS.into_iter().enumerate() {
        if n > 0 {
            separator(ui);
        }
        let mut add = false;
        section(
            ui,
            title(kind),
            "schema",
            |ui| add = add_button(ui, &format!("Ajouter un schéma {}", one(kind)), true),
            |ui| {
                ui.add(egui::Label::new(RichText::new(hint(kind)).size(SM).color(MUTED)).wrap());
                let entries: Vec<&Message> =
                    project.messages.iter().filter(|m| m.kind == kind).collect();
                if entries.is_empty() {
                    empty(ui, "Aucun schéma de ce type.");
                }
                for m in entries {
                    message_card(app, ui, &project, m);
                }
            },
        );
        if add {
            let mut added = String::new();
            app.edit(|p| added = add_message(p, base_name(kind), kind));
            open_message(app, &added);
        }
    }
}

fn message_card(app: &mut App, ui: &mut Ui, project: &Project, m: &Message) {
    let count = m.fields.len();
    card(
        app,
        ui,
        &card_id(&m.name),
        None,
        &m.name,
        &format!("{count} champ{}", if count > 1 { "s" } else { "" }),
        |app, ui| {
            if icon_btn(ui, "trash", &format!("Supprimer {}", m.name), true).clicked() {
                app.edit(|p| p.messages.retain(|x| x.name != m.name));
            }
        },
        |app, ui| message_body(app, ui, project, m),
    );
}

fn message_body(app: &mut App, ui: &mut Ui, project: &Project, m: &Message) {
    if let Some(v) = field(ui, "Nom", "", |ui| {
        commit_entry(ui, ("msg-name", &m.name), &m.name, true, "", false)
    }) {
        if !is_pascal_ident(&v) {
            app.say("Le nom doit être en PascalCase, par exemple OrderCreated.");
        } else if project.message(&v).is_some() {
            app.say(&format!("Le schéma {v} existe déjà."));
        } else {
            if app.open.remove(&card_id(&m.name)) {
                app.open.insert(card_id(&v));
            }
            if app.canvas.selected == Some(Sel::Messages(m.name.clone())) {
                app.canvas.selected = Some(Sel::Messages(v.clone()));
            }
            app.edit(|p| rename::message(p, &m.name, &v));
        }
    }

    let kinds: Vec<String> = KINDS.iter().map(|k| one(*k).to_string()).collect();
    if let Some(v) = field(ui, "Type", hint(m.kind), |ui| {
        choice(ui, ("msg-kind", &m.name), &kinds, one(m.kind))
    }) && let Some(kind) = KINDS.into_iter().find(|k| one(*k) == v)
    {
        app.edit(|p| {
            if let Some(x) = message_mut(p, &m.name) {
                x.kind = kind;
            }
        });
    }

    ui.add_space(2.0);
    fields(app, ui, project, m);
}

/// The fields of a schema, edited in place: the inspector and the API page share it. The fields of an object (a
/// field whose type is another API schema) are declared under it.
pub fn fields(app: &mut App, ui: &mut Ui, project: &Project, m: &Message) {
    fields_at(app, ui, project, m, &mut vec![m.name.clone()]);
}

fn fields_at(app: &mut App, ui: &mut Ui, project: &Project, m: &Message, path: &mut Vec<String>) {
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, f) in m.fields.iter().enumerate() {
        field_row(app, ui, project, m, i, f, path.len() == 1);
        if m.kind == MessageKind::Api
            && f.repeated
            && let FieldType::Message { name } = &f.ty
            && let Some(inner) = project.message(name)
            && inner.kind == MessageKind::Api
        {
            nested(app, ui, project, f, inner, path);
        }
    }
    if link(ui, "+ Ajouter un champ").clicked() {
        app.edit(|p| {
            let Some(x) = message_mut(p, &m.name) else {
                return;
            };
            let mut n = x.fields.len() + 1;
            while x.fields.iter().any(|f| f.name == format!("field_{n}")) {
                n += 1;
            }
            let mut f = Field::new(format!("field_{n}"), FieldType::String);
            f.tag = Some(next_tag(x));
            x.fields.push(f);
        });
    }
}

/// The fields of the elements of a list field, under it.
fn nested(
    app: &mut App,
    ui: &mut Ui,
    project: &Project,
    f: &Field,
    inner: &Message,
    path: &mut Vec<String>,
) {
    let what = format!("CHAQUE ÉLÉMENT DE {}", f.name);
    // A bar on the left, and as little width lost as possible: the inspector is narrow.
    let shown = Frame::new()
        .inner_margin(Margin {
            left: 10,
            right: 0,
            top: 0,
            bottom: 2,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(what)
                        .size(10.0)
                        .extra_letter_spacing(0.7)
                        .color(FAINT),
                );
                ui.add(
                    egui::Label::new(RichText::new(&inner.name).font(mono(XS)).color(MUTED))
                        .truncate(),
                );
            });
            if path.contains(&inner.name) {
                ui.label(
                    RichText::new("Déjà affiché plus haut.")
                        .size(SM)
                        .color(MUTED),
                );
            } else if path.len() >= MAX_DEPTH {
                ui.label(
                    RichText::new("Trop profond pour être affiché ici : ouvrez ce schéma.")
                        .size(SM)
                        .color(MUTED),
                );
            } else {
                path.push(inner.name.clone());
                // The same schema can be shown twice (two fields of the same type).
                ui.push_id(("nested", path.len(), &f.name), |ui| {
                    fields_at(app, ui, project, inner, path);
                });
                path.pop();
            }
        });
    let rect = shown.response.rect;
    ui.painter().vline(
        rect.left() + 3.0,
        rect.y_range(),
        Stroke::new(1.0, BORDER_STRONG),
    );
}

/// The widths of the checks of a field row: list, optional, default value.
const LIST_W: f32 = 32.0;
const OPT_W: f32 = 26.0;
const DEF_W: f32 = 44.0;

/// A control in a slot of a fixed width, so that the same control lines up from row to row.
fn slot<R>(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    ui.allocate_ui_with_layout(
        Vec2::new(width, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(width);
            add(ui)
        },
    )
}

/// A change of one field of one schema.
fn change(app: &mut App, message: &str, index: usize, f: impl FnOnce(&mut Field)) {
    app.edit(|p| {
        if let Some(field) = message_mut(p, message).and_then(|m| m.fields.get_mut(index)) {
            f(field);
        }
    });
}

fn field_row(
    app: &mut App,
    ui: &mut Ui,
    project: &Project,
    m: &Message,
    index: usize,
    f: &Field,
    top: bool,
) {
    let id = ("field", &m.name, index);
    // The controls of fixed width are laid first, from the right, and the name and the type share the width that is
    // really left: a row never overflows. (A row wider than the inspector widened it for the next row, which then
    // overflowed a little more: the rows made a staircase.)
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_btn(ui, "trash", &format!("Supprimer {}", f.name), true).clicked() {
                app.edit(|p| {
                    if let Some(x) = message_mut(p, &m.name)
                        && index < x.fields.len()
                    {
                        x.fields.remove(index);
                    }
                });
            }
            let is_message = matches!(f.ty, FieldType::Message { .. });
            // Each check has a slot of its own width, kept empty when the check is not there: the columns line up.
            if m.kind == MessageKind::Api && f.optional {
                ui.add_space(DEF_W + ui.spacing().item_spacing.x);
            }
            if m.kind == MessageKind::Api && !f.optional {
                // A requested field is required: left out, it is a 400 that names it. Lenient, it takes its default value.
                let lenient = slot(ui, DEF_W, |ui| {
                    widgets::check(
                        ui,
                        f.lenient,
                        RichText::new("déf.").font(mono(11.0)).color(MUTED),
                    )
                });
                lenient.response.on_hover_text(
                    "Valeur par défaut si absent : décoché, un champ absent de la requête est refusé (400) ; coché, il prend \
                     sa valeur par défaut (0, texte vide…). Un texte vide envoyé compte comme présent.",
                );
                if let Some(on) = lenient.inner {
                    change(app, &m.name, index, |x| x.lenient = on);
                }
            }
            let optional = slot(ui, OPT_W, |ui| {
                ui.add_enabled_ui(!is_message && !f.repeated, |ui| {
                    widgets::check(
                        ui,
                        f.optional,
                        RichText::new("?").font(mono(11.0)).color(MUTED),
                    )
                })
                .inner
            });
            optional
                .response
                .on_hover_text(if is_message || f.repeated {
                    "Optionnel : sans objet pour une liste ou un objet."
                } else {
                    "Optionnel : le champ peut être absent."
                });
            if let Some(on) = optional.inner {
                change(app, &m.name, index, |x| {
                    x.optional = on;
                    if on {
                        x.source = None;
                    }
                });
            }
            let repeated = slot(ui, LIST_W, |ui| {
                widgets::check(
                    ui,
                    f.repeated,
                    RichText::new("[]").font(mono(11.0)).color(MUTED),
                )
            });
            repeated
                .response
                .on_hover_text("Liste : le champ porte plusieurs valeurs (un tableau JSON).");
            if let Some(on) = repeated.inner {
                let api = m.kind == MessageKind::Api;
                change(app, &m.name, index, |x| {
                    x.repeated = on;
                    if on {
                        x.optional = false;
                        x.source = None;
                    } else if api && x.ty.is_message() {
                        // No longer a list: no longer objects either (their schema stays in the project).
                        x.ty = FieldType::String;
                    }
                });
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // The tag, then the name and the type sharing what is left (the name has the most of it).
                let rest = (ui.available_width() - 26.0 - 2.0 * 6.0).max(80.0);
                // The drop-down of the type is never narrower than 80 px (`choice`).
                let type_w = (rest * 0.4).clamp(80.0, 120.0);
                let name_w = rest - type_w;
                let (rect, r) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), egui::Sense::hover());
                ui.painter().text(
                    rect.left_center(),
                    egui::Align2::LEFT_CENTER,
                    format!("#{}", f.tag.unwrap_or(index as u32 + 1)),
                    mono(XS),
                    FAINT,
                );
                r.on_hover_text("Numéro de champ protobuf, stable");

                if let Some(v) = ui
                    .allocate_ui(Vec2::new(name_w, 24.0), |ui| {
                        commit_entry(ui, (id, "name"), &f.name, true, "", false)
                    })
                    .inner
                {
                    let taken = m.fields.iter().any(|x| x.name == v);
                    if !is_snake_ident(&v) {
                        app.say("Le nom doit être en snake_case, par exemple order_id.");
                    } else if taken {
                        app.say(&format!("Le champ {v} existe déjà."));
                    } else {
                        app.edit(|p| rename_field(p, &m.name, &f.name, &v));
                    }
                }

                if let Some(v) = ui
                    .allocate_ui(Vec2::new(type_w, 24.0), |ui| {
                        choice(
                            ui,
                            (id, "type"),
                            &type_options(project, m.kind, f.repeated),
                            &type_name(&f.ty),
                        )
                    })
                    .inner
                {
                    let (message, field_name) = (m.name.clone(), f.name.clone());
                    app.edit(|p| {
                        let ty = if v == NEW_OBJECT {
                            let Some(f) = p.message(&message).and_then(|m| m.fields.get(index)) else {
                                return;
                            };
                            let name = object_name(p, &message, f);
                            p.messages.push(Message {
                                name: name.clone(),
                                kind: MessageKind::Api,
                                fields: vec![Field::new("id", FieldType::String)],
                            });
                            FieldType::Message { name }
                        } else {
                            parse_type(&v)
                        };
                        let Some(x) = message_mut(p, &message)
                            .and_then(|m| m.fields.get_mut(index))
                            .filter(|x| x.name == field_name)
                        else {
                            return;
                        };
                        x.ty = ty;
                        if matches!(x.ty, FieldType::Message { .. }) {
                            x.optional = false;
                        }
                        let ty = x.ty.clone();
                        x.rules.retain(|r| r.applies_to(&ty));
                        let left: Vec<&str> = x.rules.iter().map(Rule::kind).collect();
                        x.rule_messages
                            .retain(|k, _| k == "required" || left.contains(&k.as_str()));
                        if !is_text(&x.ty) {
                            x.normalize.clear();
                            x.source = None;
                        }
                    });
                }

            });
        });
    });
    // What an RPC receives has rules too.
    let called = project
        .services
        .iter()
        .flat_map(|s| &s.rpcs)
        .any(|r| r.request == m.name);
    let ruled = is_text(&f.ty) || f.ty.is_number();
    if m.kind == MessageKind::Proto && ruled && ((top && called) || f.is_checked()) {
        rules_row(app, ui, &m.name, index, f);
    }
    if m.kind == MessageKind::Api && ruled {
        // Sources and rules are about what a route receives: a schema that is only an answer has neither.
        let routes = || project.services.iter().flat_map(|s| &s.routes);
        let received = routes().any(|r| r.request == m.name);
        let only_answer = top && !received && routes().any(|r| r.response == m.name);
        if top && is_text(&f.ty) && (received || f.source.is_some()) && !f.repeated && !f.optional {
            source_row(app, ui, project, &m.name, index, f);
        }
        if !only_answer || f.is_checked() {
            rules_row(app, ui, &m.name, index, f);
        }
    }
}

/// Where the route reads the field: the body or the query string, a header, a cookie (plain text fields of the
/// schema a route receives).
fn source_row(
    app: &mut App,
    ui: &mut Ui,
    project: &Project,
    message: &str,
    index: usize,
    f: &Field,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(36.0);
        ui.label(
            RichText::new("LU DEPUIS")
                .size(10.0)
                .extra_letter_spacing(0.7)
                .color(FAINT),
        )
        .on_hover_text(
            "D'où la route lit ce champ. Un en-tête ou un cookie est relu à chaque requête : le corps ne peut pas le fournir.",
        );
        if f.source.is_none() && in_path(project, message, &f.name) {
            ui.label(RichText::new("chemin").size(SM).color(SERVICE));
            return;
        }
        let (current, name) = match &f.source {
            Some(RequestSource::Header { name }) => (SOURCE_HEADER, name.as_str()),
            Some(RequestSource::Cookie { name }) => (SOURCE_COOKIE, name.as_str()),
            Some(RequestSource::RawBody) => (SOURCE_RAW, ""),
            None => (SOURCE_BODY, ""),
        };
        let options = [SOURCE_BODY, SOURCE_HEADER, SOURCE_COOKIE, SOURCE_RAW].map(String::from);
        let picked = ui
            .allocate_ui(Vec2::new(118.0, 24.0), |ui| {
                choice(ui, ("source", message, index), &options, current)
            })
            .inner;
        if let Some(v) = picked {
            // A name to start from: `X-Frontend-Id` for the field `frontend_id`.
            let header = format!(
                "X-{}",
                f.name
                    .split('_')
                    .map(pascal)
                    .collect::<Vec<_>>()
                    .join("-")
            );
            let source = match v.as_str() {
                SOURCE_HEADER => Some(RequestSource::Header {
                    name: if name.is_empty() { header } else { name.to_string() },
                }),
                SOURCE_COOKIE => Some(RequestSource::Cookie {
                    name: if name.is_empty() { f.name.clone() } else { name.to_string() },
                }),
                SOURCE_RAW => Some(RequestSource::RawBody),
                _ => None,
            };
            change(app, message, index, |x| x.source = source);
        }
        if matches!(
            f.source,
            Some(RequestSource::Header { .. } | RequestSource::Cookie { .. })
        ) {
            let w = ui.available_width().max(80.0);
            if let Some(v) = ui
                .allocate_ui(Vec2::new(w, 24.0), |ui| {
                    commit_entry(ui, ("source-name", message, index), name, true, "X-Frontend-ID", false)
                })
                .inner
            {
                change(app, message, index, |x| match &mut x.source {
                    Some(RequestSource::Header { name } | RequestSource::Cookie { name }) => *name = v,
                    Some(RequestSource::RawBody) | None => {}
                });
            }
        }
    });
}

/// What a request must satisfy, checked before any step runs, and what is done to a text before that.
fn rules_row(app: &mut App, ui: &mut Ui, message: &str, index: usize, f: &Field) {
    let mut pending: Option<RulesChange> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(36.0);
        ui.label(
            RichText::new("RÈGLES")
                .size(10.0)
                .extra_letter_spacing(0.7)
                .color(FAINT),
        );
        // A short entry inside a rule, applied when it is left.
        let short = |ui: &mut Ui, what: &str, width: f32, value: &str, hint: &str| {
            ui.allocate_ui(Vec2::new(width, 22.0), |ui| {
                commit_entry(ui, (what, message, index), value, true, hint, true)
            })
            .inner
        };
        for (label, n) in NORMALIZED {
            if !f.normalize.contains(&n) {
                continue;
            }
            Frame::new()
                .fill(PANEL2)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(6)
                .inner_margin(Margin {
                    left: 8,
                    right: 2,
                    top: 2,
                    bottom: 2,
                })
                .show(ui, |ui| {
                    ui.label(RichText::new(label).size(SM)).on_hover_text(
                        "Fait avant de vérifier les règles : les étapes reçoivent le texte ainsi.",
                    );
                    if icon_btn(ui, "x", &format!("Ne plus mettre {} {label}", f.name), false)
                        .clicked()
                    {
                        pending = Some(Box::new(move |x| x.normalize.retain(|y| *y != n)));
                    }
                });
        }
        for (i, r) in f.rules.iter().enumerate() {
            Frame::new()
                .fill(PANEL2)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(6)
                .inner_margin(Margin {
                    left: 8,
                    right: 2,
                    top: 2,
                    bottom: 2,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    match r {
                        Rule::Length { min, max } => {
                            let (min, max) = (*min, *max);
                            ui.label(RichText::new("longueur").size(SM));
                            if let Some(v) = ui
                                .allocate_ui(Vec2::new(46.0, 22.0), |ui| {
                                    number(
                                        ui,
                                        ("rule-lo", message, index),
                                        i64::from(min),
                                        0,
                                        1_000_000,
                                    )
                                })
                                .inner
                            {
                                pending = Some(Box::new(move |x| {
                                    x.rules[i] = Rule::Length { min: v as u32, max };
                                }));
                            }
                            ui.label(RichText::new("à").size(SM));
                            if let Some(v) = ui
                                .allocate_ui(Vec2::new(46.0, 22.0), |ui| {
                                    number(
                                        ui,
                                        ("rule-hi", message, index),
                                        i64::from(max),
                                        0,
                                        1_000_000,
                                    )
                                })
                                .inner
                            {
                                pending = Some(Box::new(move |x| {
                                    x.rules[i] = Rule::Length { min, max: v as u32 };
                                }));
                            }
                            ui.label(RichText::new("car.").font(mono(XS)).color(FAINT));
                        }
                        Rule::Email => {
                            ui.label(RichText::new("E-mail").size(SM));
                        }
                        Rule::Siren => {
                            ui.label(RichText::new("SIREN").size(SM));
                        }
                        Rule::Siret => {
                            ui.label(RichText::new("SIRET").size(SM));
                        }
                        Rule::VatNumber => {
                            ui.label(RichText::new("N° de TVA").size(SM));
                        }
                        Rule::Gtin => {
                            ui.label(RichText::new("Code-barres (GTIN)").size(SM));
                        }
                        Rule::Date { min, max } => {
                            let (min, max) = (min.clone(), max.clone());
                            let text = |v: String| Some(v).filter(|v| !v.is_empty());
                            ui.label(RichText::new("date du").size(SM));
                            let lo = min.as_deref().unwrap_or_default();
                            if let Some(v) = short(ui, "rule-from", 92.0, lo, "AAAA-MM-JJ") {
                                let max = max.clone();
                                pending = Some(Box::new(move |x| {
                                    x.rules[i] = Rule::Date { min: text(v), max };
                                }));
                            }
                            ui.label(RichText::new("au").size(SM));
                            let hi = max.as_deref().unwrap_or_default();
                            if let Some(v) = short(ui, "rule-to", 92.0, hi, "AAAA-MM-JJ") {
                                pending = Some(Box::new(move |x| {
                                    x.rules[i] = Rule::Date { min, max: text(v) };
                                }));
                            }
                        }
                        Rule::OneOf { values, list } => {
                            const OWN: &str = "valeurs";
                            const CURRENCIES: &str = "devises";
                            const ZONES: &str = "fuseaux";
                            ui.label(RichText::new("parmi").size(SM));
                            let now = match list {
                                None => OWN,
                                Some(KnownList::Currencies) => CURRENCIES,
                                Some(KnownList::TimeZones) => ZONES,
                            };
                            let options = [OWN, CURRENCIES, ZONES].map(String::from);
                            if let Some(v) = ui
                                .allocate_ui(Vec2::new(92.0, 24.0), |ui| {
                                    choice(ui, ("rule-list", message, index), &options, now)
                                })
                                .inner
                            {
                                let list = match v.as_str() {
                                    CURRENCIES => Some(KnownList::Currencies),
                                    ZONES => Some(KnownList::TimeZones),
                                    _ => None,
                                };
                                let values = match list {
                                    None => vec!["valeur".to_string()],
                                    Some(_) => vec![],
                                };
                                pending = Some(Box::new(move |x| {
                                    x.rules[i] = Rule::OneOf { values, list };
                                }));
                            }
                            if list.is_none()
                                && let Some(v) =
                                    short(ui, "rule-values", 170.0, &values.join(", "), "a, b, c")
                            {
                                let values = v
                                    .split(',')
                                    .map(|v| v.trim().to_string())
                                    .filter(|v| !v.is_empty())
                                    .collect();
                                pending = Some(Box::new(move |x| {
                                    x.rules[i] = Rule::OneOf { values, list: None };
                                }));
                            }
                        }
                        Rule::Range {
                            min,
                            max,
                            exclusive_min,
                            exclusive_max,
                            max_decimals,
                        } => {
                            // Every change starts from the rule as it is.
                            let mut next = r.clone();
                            let mut changed = false;
                            for (what, sign, open, bound_now, strict) in [
                                ("rule-min", "≥", ">", min, exclusive_min),
                                ("rule-max", "≤", "<", max, exclusive_max),
                            ] {
                                let low = what == "rule-min";
                                let shown = if *strict { open } else { sign };
                                if ui
                                    .button(RichText::new(shown).size(SM))
                                    .on_hover_text("Borne comprise ou exclue")
                                    .clicked()
                                    && bound_now.is_some()
                                    && let Rule::Range {
                                        exclusive_min,
                                        exclusive_max,
                                        ..
                                    } = &mut next
                                {
                                    let side = if low { exclusive_min } else { exclusive_max };
                                    *side = !*side;
                                    changed = true;
                                }
                                let text =
                                    bound_now.as_ref().map(ToString::to_string).unwrap_or_default();
                                if let Some(v) = short(ui, what, 60.0, &text, "—")
                                    && (v.is_empty() || bound(&v).is_some())
                                    && let Rule::Range {
                                        min,
                                        max,
                                        exclusive_min,
                                        exclusive_max,
                                        ..
                                    } = &mut next
                                {
                                    let (side, strict) = if low {
                                        (min, exclusive_min)
                                    } else {
                                        (max, exclusive_max)
                                    };
                                    *side = bound(&v);
                                    *strict = *strict && side.is_some();
                                    changed = true;
                                }
                            }
                            if !f.ty.is_integer() {
                                let text = max_decimals.map(|n| n.to_string()).unwrap_or_default();
                                if let Some(v) = short(ui, "rule-decimals", 40.0, &text, "—")
                                    && (v.is_empty() || v.parse::<u32>().is_ok())
                                    && let Rule::Range { max_decimals, .. } = &mut next
                                {
                                    *max_decimals = v.parse().ok();
                                    changed = true;
                                }
                                ui.label(RichText::new("décimales").font(mono(XS)).color(FAINT));
                            }
                            if changed {
                                pending = Some(Box::new(move |x| x.rules[i] = next));
                            }
                        }
                        Rule::Pattern { pattern } => {
                            ui.label(RichText::new("motif").size(SM)).on_hover_text(
                                "Une expression régulière que le texte entier doit suivre (sans ^ ni $).",
                            );
                            if let Some(v) = short(ui, "rule-pattern", 170.0, pattern, "[A-Z0-9]+") {
                                pending = Some(Box::new(move |x| {
                                    x.rules[i] = Rule::Pattern { pattern: v };
                                }));
                            }
                        }
                    }
                    let kind = r.kind();
                    let said = f.rule_messages.get(kind).map_or("", String::as_str);
                    if let Some(v) = short(ui, &format!("rule-said-{kind}"), 120.0, said, "message…") {
                        pending = Some(Box::new(move |x| {
                            if v.is_empty() {
                                x.rule_messages.remove(kind);
                            } else {
                                x.rule_messages.insert(kind.to_string(), v);
                            }
                        }));
                    }
                    if icon_btn(
                        ui,
                        "x",
                        &format!("Retirer la règle {} de {}", r.kind(), f.name),
                        false,
                    )
                    .clicked()
                    {
                        pending = Some(Box::new(move |x| {
                            let gone = x.rules.remove(i);
                            x.rule_messages.remove(gone.kind());
                        }));
                    }
                });
        }
        let left: Vec<(&str, Rule)> = starting_rules(&f.ty)
            .into_iter()
            .filter(|(_, r)| !f.rules.iter().any(|x| x.kind() == r.kind()))
            .collect();
        // One case at most: the other one is offered once it is taken off.
        let cased = f.normalize.iter().any(|n| *n != Normalize::Trim);
        let texts: Vec<(&str, Normalize)> = NORMALIZED
            .into_iter()
            .filter(|(_, n)| is_text(&f.ty) && !f.normalize.contains(n))
            .filter(|(_, n)| *n == Normalize::Trim || !cased)
            .collect();
        if !left.is_empty() || !texts.is_empty() {
            let prompt = "+ règle…".to_string();
            let mut options = vec![prompt.clone()];
            options.extend(left.iter().map(|(l, _)| (*l).to_string()));
            options.extend(texts.iter().map(|(l, _)| (*l).to_string()));
            if let Some(v) = ui
                .allocate_ui(Vec2::new(100.0, 24.0), |ui| {
                    choice(ui, ("rule-add", message, index), &options, &prompt)
                })
                .inner
            {
                if let Some((_, rule)) = left.iter().find(|(l, _)| *l == v) {
                    let rule = rule.clone();
                    pending = Some(Box::new(move |x| x.rules.push(rule)));
                } else if let Some((_, n)) = texts.iter().find(|(l, _)| *l == v) {
                    let n = *n;
                    pending = Some(Box::new(move |x| x.normalize.push(n)));
                }
            }
        }
    });
    if let Some(apply) = pending {
        change(app, message, index, apply);
    }
}

/// Renames a field and what points at it: the key of the topics that carry the schema, the `{param}` of the paths, the
/// field a step that reads a workbook fills.
fn rename_field(p: &mut Project, message: &str, from: &str, to: &str) {
    let Some(field) =
        message_mut(p, message).and_then(|m| m.fields.iter_mut().find(|f| f.name == from))
    else {
        return;
    };
    field.name = to.to_string();
    sb_app::rename::message_field(p, message, from, to);
    for t in p.topics.iter_mut().filter(|t| t.message == message) {
        if t.key_field.as_deref() == Some(from) {
            t.key_field = Some(to.to_string());
        }
    }
    for s in &mut p.services {
        for r in s.routes.iter_mut().filter(|r| r.request == message) {
            r.path = r.path.replace(&format!("{{{from}}}"), &format!("{{{to}}}"));
        }
    }
}
