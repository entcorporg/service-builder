//! The fields of a step that hold a structure (cookies, `WHERE` conditions, the values of an insert, the claims of a
//! token…): each is edited with its own widgets, as in the web version, never as JSON typed by hand. What a step
//! needs to be shaped is a schema of the project, chosen in a list.
//! (Used by `stepcards`.) Every editor returns the new text of the field, in the form the step understands, when the
//! user changed something.

use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, Stroke, Ui, Vec2};
use sb_app::scope::Var;
use sb_app::stepform::{self, Kind};
use sb_model::{
    Assignment, CmpOp, Column, Cookie, Expr, Field, JwksSource, ResponseHeader, SameSite,
    SqlCondition, SqlJoin, SqlJoinKind, SqlJoinOn, SqlMissing, SqlOnConflict, SqlOrderFrom,
    SqlSort, SqlTest, Step, Table, Weakness,
};
use serde_json::Value;

use super::assignments::{expr_editor, sql_expr_editor};
use super::common::{commit_entry, icon_btn, link};
use crate::app::App;
use crate::theme::*;
use crate::widgets;

pub(super) const OPS: [(&str, CmpOp); 6] = [
    ("=", CmpOp::Eq),
    ("≠", CmpOp::Ne),
    (">", CmpOp::Gt),
    ("≥", CmpOp::Ge),
    ("<", CmpOp::Lt),
    ("≤", CmpOp::Le),
];

pub(super) const STATUSES: [(u16, &str); 9] = [
    (400, "requête invalide"),
    (401, "non authentifié"),
    (403, "interdit"),
    (404, "introuvable"),
    (409, "conflit"),
    (422, "entité invalide"),
    (429, "trop de requêtes"),
    (500, "erreur interne"),
    (503, "indisponible"),
];

pub(super) fn small(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(FAINT));
}

/// Gives the control the width left, minus `reserve` for what comes after it on the line.
pub(super) fn fill<R>(ui: &mut Ui, reserve: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let w = (ui.available_width() - reserve).max(60.0);
    let h = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(Vec2::new(w, h), Layout::left_to_right(Align::Center), add)
        .inner
}

/// Whether a field of a step is edited with widgets of its own here. `table`: the step names a table of the service
/// (the fields of a query are edited against its columns). A field that holds a structure and has none could only be
/// set in the project file: a test keeps that from happening.
pub fn has_editor(kind: &str, key: &str, spec_kind: &Kind, table: bool) -> bool {
    match (kind, key) {
        ("respond", "cookies")
        | ("respond", "headers")
        | ("sql", "where")
        | ("sql", "missing")
        | ("verifyJwt", "source")
        | ("verifyJwt", "schema")
        | ("cacheGet" | "cacheSet" | "cacheUpdate", "schema")
        | ("sql", "into") => true,
        ("hashPassword" | "verifyPassword", "weakness") => true,
        ("httpCall", "auth" | "response" | "onError" | "bodyFormat" | "service") => true,
        ("sql", "values") => table,
        ("sql", "table") => true,
        (
            "sql",
            "columns" | "conflict" | "columnAs" | "orderBy" | "joins" | "thenBy" | "orderFrom"
            | "cursor" | "onConflict",
        ) => table,
        ("sql", "computed" | "groupBy" | "measures" | "aggregates" | "children" | "filter") => {
            table
        }
        ("callRpc" | "httpCall", "circuit") => true,
        ("checkQuota", "period") => true,
        ("verifyPassword" | "totpVerify" | "recoveryCodeUse" | "passkeyLoginFinish", "onFail") => {
            true
        }
        ("fail", "publish") => true,
        ("refreshRotate", "onReplay") => true,
        ("passwordStrength", "inputs") => true,
        ("verifyJwt", "otherIssuer") => true,
        ("include", "fragment") => true,
        ("pdfTable", "columns") => true,
        ("xlsxRead", "fields" | "schema" | "rejectedSchema" | "layout" | "mode") => true,
        ("pdfDocument", "format") | ("pdfSeparator", "kind") => true,
        (k, "align" | "rightAlign") if k.starts_with("pdf") => true,
        _ => matches!(spec_kind, Kind::Assignments),
    }
}

/// The editor of a field that holds a structure, or nothing when the field is an ordinary one (`None`, nothing is
/// drawn). Otherwise it draws `name` and the editor, and returns the new text of the field when it changed.
#[allow(clippy::too_many_arguments)]
pub fn structured(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    name: &str,
    step: &Step,
    service: usize,
    spec: &stepform::Spec,
    text: &str,
    vars: &[Var],
) -> Option<Option<String>> {
    let v = serde_json::to_value(step).ok()?;
    let kind = v["type"].as_str()?;
    let table = table_of(app, service, &v);
    // What is drawn depends on the field: decide first whether there is an editor, then draw the name above it.
    let known = has_editor(kind, &spec.key, &spec.kind, table.is_some());
    if !known {
        return None;
    }
    ui.label(RichText::new(name).size(11.0).color(FAINT));
    let query = Query::of(app, service, &v);
    let out = match (kind, spec.key.as_str()) {
        ("respond", "cookies") => cookies(app, ui, id, text, vars),
        ("respond", "headers") => response_headers(app, ui, id, text, vars),
        ("sql", "table") => table_pick(app, ui, id, service, text),
        ("include", "fragment") => fragment_pick(app, ui, id, service, text),
        ("sql", "columns" | "conflict") => columns_ticks(ui, &query?, text),
        ("sql", "columnAs") => column_as(ui, id, &v, text),
        ("sql", "orderBy") => order_pick(ui, id, &row_choices(&query?, &v), text),
        ("sql", "joins") => joins(app, ui, id, service, &query?, text),
        ("sql", "thenBy") => then_by(ui, id, &row_choices(&query?, &v), text),
        ("sql", "orderFrom") => order_from(app, ui, id, &row_choices(&query?, &v), text, vars),
        ("sql", "cursor") => cursor(app, ui, id, &query?, &v, text, vars),
        ("sql", "where") => conditions(app, ui, id, query.as_ref(), text, vars),
        ("sql", "missing") => missing(app, ui, id, text, vars),
        ("sql", "onConflict") => on_conflict(app, ui, id, service, step, text, vars),
        ("sql", "computed") => {
            let cols = query?.choices();
            super::stepshape::computed(app, ui, id, &cols, text, vars, "un champ calculé")
        }
        ("sql", "groupBy") => {
            let cols = query?.choices();
            super::stepshape::computed(app, ui, id, &cols, text, vars, "une clé de regroupement")
        }
        ("sql", "measures") => {
            let cols = query?.choices();
            super::stepshape::measures(app, ui, id, &cols, text, vars)
        }
        ("sql", "filter") => {
            super::stepshape::filter(app, ui, id, &row_choices(&query?, &v), text, vars)
        }
        ("sql", "aggregates") => {
            super::stepshape::aggregates(app, ui, id, service, &query?, text, vars)
        }
        ("sql", "children") => {
            super::stepshape::children(app, ui, id, service, &query?, text, vars)
        }
        ("callRpc" | "httpCall", "circuit") => super::stepshape::circuit(ui, id, text),
        ("checkQuota", "period") => super::stepshape::period(ui, id, text),
        ("verifyPassword" | "totpVerify" | "recoveryCodeUse" | "passkeyLoginFinish", "onFail")
        | ("refreshRotate", "onReplay") => {
            super::stepshape::on_fail(app, ui, id, service, text, vars)
        }
        ("fail", "publish") => super::stepshape::refusal_event(app, ui, id, service, text, vars),
        ("passwordStrength", "inputs") => {
            super::stepshape::values(app, ui, id, text, vars, "+ Ajouter un texte")
        }
        ("verifyJwt", "otherIssuer") => super::stepshape::other_issuer(ui, id, text),
        ("pdfTable", "columns") => super::stepshape::pdf_columns(app, ui, id, &v, text, vars),
        ("xlsxRead", "fields") => xlsx_fields(app, ui, id, &v, text),
        ("xlsxRead", "schema") => schema_pick(app, ui, id, text, false),
        ("xlsxRead", "rejectedSchema") => api_schema_or_none(
            app,
            ui,
            id,
            text,
            "aucun : une case refusée refuse le classeur",
        ),
        ("xlsxRead", "layout") => labelled(ui, id, text, &XLSX_LAYOUTS),
        ("xlsxRead", "mode") => labelled(ui, id, text, &XLSX_MODES),
        ("pdfDocument", "format") => labelled(ui, id, text, &PDF_FORMATS),
        ("pdfSeparator", "kind") => labelled(ui, id, text, &PDF_SEPARATORS),
        (k, "align" | "rightAlign") if k.starts_with("pdf") => labelled(ui, id, text, &PDF_ALIGNS),
        ("sql", "values") => column_values(app, ui, id, &table?, text, vars),
        ("verifyJwt", "source") => jwks_source(app, ui, id, text),
        ("verifyJwt", "schema") => schema_pick(app, ui, id, text, false),
        ("cacheGet" | "cacheSet" | "cacheUpdate", "schema") => {
            schema_pick(app, ui, id, text, false)
        }
        ("sql", "into") => schema_pick(app, ui, id, text, true),
        ("hashPassword" | "verifyPassword", "weakness") => weakness(app, ui, id, text, vars),
        ("httpCall", "auth") => labelled(ui, id, text, &HTTP_AUTH),
        ("httpCall", "onError") => labelled(ui, id, text, &HTTP_ON_ERROR),
        ("httpCall", "bodyFormat") => labelled(ui, id, text, &HTTP_BODY_FORMAT),
        ("httpCall", "response") => http_response(app, ui, id, text),
        ("httpCall", "service") => http_service(app, ui, id, service, text),
        _ => {
            let noun = match spec.key.as_str() {
                "claims" => "un claim",
                "data" => "une donnée",
                "headers" => "un en-tête",
                "query" => "un paramètre",
                "params" => "une valeur",
                "body" => "un champ du corps",
                "lines" => "une ligne",
                _ => "un champ",
            };
            pairs(app, ui, id, noun, text, vars)
        }
    };
    Some(out)
}

/// The columns of a query, and in a select what it computes for each row: what a filter and a sort can name.
fn row_choices(q: &Query, step: &Value) -> Vec<String> {
    let mut out = q.choices();
    if step["op"] == "select" {
        for key in ["computed", "aggregates"] {
            let fields = step[key].as_array().into_iter().flatten();
            out.extend(fields.filter_map(|f| f["field"].as_str().map(String::from)));
        }
    }
    out
}

fn table_of(app: &App, service: usize, step: &Value) -> Option<Table> {
    let name = step["table"].as_str()?;
    app.project()
        .services
        .get(service)?
        .tables
        .iter()
        .find(|t| t.name == name)
        .cloned()
}

pub(super) fn parse<T: serde::de::DeserializeOwned + Default>(text: &str) -> T {
    serde_json::from_str(text).unwrap_or_default()
}

pub(super) fn push<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn expr_of(value: Option<Expr>) -> Expr {
    value.unwrap_or(Expr::Literal {
        value: Value::String(String::new()),
    })
}

fn op_name(op: CmpOp) -> &'static str {
    OPS.iter().find(|(_, o)| *o == op).map_or("=", |(n, _)| *n)
}

fn op_names() -> Vec<String> {
    OPS.iter().map(|(n, _)| (*n).to_string()).collect()
}

/// What a condition tests, as it is read in the list: the comparison operators, then the other tests.
const TESTS: [(&str, SqlTest); 5] = [
    ("est dans la liste", SqlTest::In),
    ("contient", SqlTest::Contains),
    ("commence par", SqlTest::StartsWith),
    ("est nul", SqlTest::IsNull),
    ("n’est pas nul", SqlTest::IsNotNull),
];

fn test_names() -> Vec<String> {
    let mut v = op_names();
    v.extend(TESTS.iter().map(|(n, _)| (*n).to_string()));
    v
}

fn test_name(c: &SqlCondition) -> String {
    match TESTS.iter().find(|(_, t)| *t == c.test) {
        Some((n, _)) => (*n).to_string(),
        None => op_name(c.op).to_string(),
    }
}

fn set_test(c: &mut SqlCondition, word: &str) {
    if let Some((_, t)) = TESTS.iter().find(|(n, _)| *n == word) {
        c.test = *t;
    } else if let Some((_, o)) = OPS.iter().find(|(n, _)| *n == word) {
        c.test = SqlTest::Compare;
        c.op = *o;
    }
}

pub(super) fn status_words() -> Vec<String> {
    STATUSES.iter().map(|(c, w)| format!("{c} · {w}")).collect()
}

// ---- password weakness ----

/// The judgment of a clear password that refuses nothing: a box to tick, then the name of the `bool` it fills, the
/// score under which the password is weak, and the texts it must not be made of. Returns `""` when it is turned off.
fn weakness(app: &mut App, ui: &mut Ui, id: egui::Id, text: &str, vars: &[Var]) -> Option<String> {
    let current: Option<Weakness> = serde_json::from_str(text).ok();
    let mut on = current.is_some();
    let mut out = None;
    if ui
        .checkbox(&mut on, "Signaler un mot de passe faible (sans le refuser)")
        .changed()
    {
        return Some(if on {
            push(&Weakness {
                bind: "weak_password".into(),
                below: sb_model::DEFAULT_MIN_PASSWORD_SCORE,
                inputs: vec![],
            })
        } else {
            String::new()
        });
    }
    let w = current?;
    ui.horizontal(|ui| {
        small(ui, "Vrai si faible, dans");
        if let Some(v) = commit_entry(ui, id.with("bind"), &w.bind, true, "weak_password", false) {
            out = Some(push(&Weakness {
                bind: v,
                ..w.clone()
            }));
        }
    });
    ui.horizontal(|ui| {
        small(ui, "Faible sous le score (0 à 4)");
        if let Some(v) = commit_entry(ui, id.with("below"), &w.below.to_string(), true, "", false)
            && let Ok(n) = v.trim().parse::<u8>()
        {
            out = Some(push(&Weakness {
                below: n.min(4),
                ..w.clone()
            }));
        }
    });
    small(
        ui,
        "Textes que le mot de passe ne doit pas contenir (e-mail, nom)",
    );
    let mut inputs = w.inputs.clone();
    let mut changed = false;
    let mut remove = None;
    for (i, input) in inputs.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            fill(ui, 32.0, |ui| {
                if let Some(Some(e)) =
                    expr_editor(app, ui, (id, "input", i), None, false, Some(&*input), vars)
                {
                    *input = e;
                    changed = true;
                }
            });
            if icon_btn(ui, "trash", "Retirer ce texte", true).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        inputs.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter un texte").clicked() {
        inputs.push(expr_of(None));
        changed = true;
    }
    if changed {
        out = Some(push(&Weakness { inputs, ..w }));
    }
    out
}

// ---- schemas ----

/// A schema is picked in a list: the API schemas for a token, the proto and API ones for the rows of a table.
fn schema_pick(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    text: &str,
    optional: bool,
) -> Option<String> {
    let none = "aucun : une ligne typée par les colonnes".to_string();
    let mut options: Vec<String> = if optional { vec![none.clone()] } else { vec![] };
    options.extend(
        app.project()
            .messages
            .iter()
            .filter(|m| {
                if optional {
                    m.kind != sb_model::MessageKind::Event
                } else {
                    m.kind == sb_model::MessageKind::Api
                }
            })
            .map(|m| m.name.clone()),
    );
    let current = if text.trim().is_empty() && optional {
        none.clone()
    } else {
        text.to_string()
    };
    super::assignments::pick(ui, id.with("schema"), &current, &options, f32::MAX)
        .map(|v| if v == none { String::new() } else { v })
}

// ---- outbound HTTP calls ----

/// Where a block of a PDF document sits (the word of the model, then what the person reads).
pub(super) const PDF_ALIGNS: [(&str, &str); 3] = [
    ("left", "à gauche"),
    ("center", "au centre"),
    ("right", "à droite"),
];

const PDF_FORMATS: [(&str, &str); 3] = [
    ("a4", "A4 (210 × 297 mm)"),
    ("a5", "A5 (148 × 210 mm)"),
    ("letter", "Letter (8,5 × 11 pouces)"),
];

const PDF_SEPARATORS: [(&str, &str); 3] = [
    ("space", "un espace"),
    ("line", "un trait sur la largeur de la page"),
    ("pageBreak", "un saut de page"),
];

/// How the secret of a call is sent (the word of the model, then what the person reads).
const HTTP_AUTH: [(&str, &str); 4] = [
    ("", "aucune"),
    ("bearer", "jeton Bearer"),
    ("basic", "Basic : utilisateur et mot de passe"),
    ("apiKey", "clé d’API dans un en-tête"),
];

const HTTP_ON_ERROR: [(&str, &str); 2] = [
    (
        "fail",
        "arrêter le flux : la transaction est annulée, la route répond une erreur",
    ),
    (
        "continue",
        "continuer : le flux lit le statut et décide (0 : personne n’a répondu)",
    ),
];

const HTTP_BODY_FORMAT: [(&str, &str); 2] = [
    (
        "form",
        "formulaire (x-www-form-urlencoded) : Stripe, Twilio",
    ),
    ("json", "JSON"),
];

/// A choice between words of the model, shown with a sentence each.
fn labelled(ui: &mut Ui, id: egui::Id, text: &str, options: &[(&str, &str)]) -> Option<String> {
    let labels: Vec<String> = options.iter().map(|(_, l)| (*l).to_string()).collect();
    let current = options
        .iter()
        .find(|(w, _)| *w == text.trim())
        .map_or(text, |(_, l)| *l);
    super::assignments::pick(ui, id.with("labelled"), current, &labels, f32::MAX).and_then(|l| {
        options
            .iter()
            .find(|(_, label)| *label == l)
            .map(|(w, _)| (*w).to_string())
    })
}

/// How a sheet is read (the word of the model, then what the person reads).
const XLSX_LAYOUTS: [(&str, &str); 2] = [
    (
        "table",
        "un tableau : une ligne d’en-tête, un élément par ligne",
    ),
    (
        "crosstab",
        "un tableau croisé : un élément par case remplie",
    ),
];

/// What a cell that cannot be read does.
const XLSX_MODES: [(&str, &str); 2] = [
    (
        "allOrNothing",
        "tout ou rien : le classeur est refusé (400)",
    ),
    (
        "partial",
        "partiel : le reste est lu, les cases refusées sont rendues",
    ),
];

/// What a field of the item of a sheet can be read from, by layout (the source of the model, then what the person reads).
const XLSX_TABLE_SOURCES: [(sb_model::XlsxSource, &str); 2] = [
    (sb_model::XlsxSource::Column, "la colonne nommée"),
    (sb_model::XlsxSource::Cell, "la position de la ligne (A3)"),
];
const XLSX_CROSSTAB_SOURCES: [(sb_model::XlsxSource, &str); 4] = [
    (sb_model::XlsxSource::Label, "la colonne de libellés n°"),
    (sb_model::XlsxSource::Header, "la ligne d’en-tête n°"),
    (sb_model::XlsxSource::Value, "le contenu de la case"),
    (sb_model::XlsxSource::Cell, "la position de la case (C3)"),
];

/// Where each field of the item of a workbook is read: one line per field of the schema the step names, with what
/// fills it. A table reads a field from the column named like it unless another is given; a crosstab reads it from a
/// label, a header, the cell or its place.
fn xlsx_fields(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    step: &Value,
    text: &str,
) -> Option<String> {
    use sb_model::{XlsxField, XlsxSource};
    let crosstab = step["layout"] == "crosstab";
    let schema = step["schema"].as_str().unwrap_or_default();
    let Some(item) = app.project().message(schema).cloned() else {
        small(ui, "Choisissez d’abord le schéma d’un élément.");
        return None;
    };
    let current: Vec<XlsxField> = parse(text);
    let sources: &[(XlsxSource, &str)] = if crosstab {
        &XLSX_CROSSTAB_SOURCES
    } else {
        &XLSX_TABLE_SOURCES
    };
    let none = if crosstab {
        "rien (champ optionnel)"
    } else {
        "la colonne du même nom"
    };
    let mut options = vec![none.to_string()];
    options.extend(sources.iter().map(|(_, label)| (*label).to_string()));
    // The entries in the order of the schema; one that names a field the schema no longer has goes with the next change.
    let rebuilt = |changed: &str, with: Option<XlsxField>| {
        let list: Vec<XlsxField> = item
            .fields
            .iter()
            .filter_map(|f| {
                if f.name == changed {
                    with.clone()
                } else {
                    current.iter().find(|e| e.field == f.name).cloned()
                }
            })
            .collect();
        push(&list)
    };
    let mut out = None;
    for (i, f) in item.fields.iter().enumerate() {
        let entry = current.iter().find(|e| e.field == f.name);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&f.name).font(mono(SM)));
            small(ui, "←");
            let label = entry
                .and_then(|e| sources.iter().find(|(s, _)| *s == e.from))
                .map_or(none, |(_, label)| *label);
            if let Some(picked) =
                super::assignments::pick(ui, id.with(("from", i)), label, &options, 210.0)
            {
                let with = sources
                    .iter()
                    .find(|(_, label)| *label == picked)
                    .map(|(from, _)| XlsxField {
                        field: f.name.clone(),
                        from: *from,
                        index: None,
                        // The header to look for: the name of the field until the person types the real one.
                        name: (*from == XlsxSource::Column).then(|| f.json_key().to_string()),
                    });
                out = Some(rebuilt(&f.name, with));
            }
            let Some(entry) = entry else { return };
            match entry.from {
                XlsxSource::Label | XlsxSource::Header => {
                    let shown = entry.index.unwrap_or(1).to_string();
                    if let Some(v) =
                        commit_entry(ui, id.with(("index", i)), &shown, true, "1", false)
                        && let Ok(n) = v.trim().parse::<u32>()
                    {
                        out = Some(rebuilt(
                            &f.name,
                            Some(XlsxField {
                                index: Some(n.clamp(1, sb_model::XLSX_MAX_HEADERS)),
                                ..entry.clone()
                            }),
                        ));
                    }
                }
                XlsxSource::Column => {
                    let shown = entry.name.clone().unwrap_or_default();
                    if let Some(v) = commit_entry(
                        ui,
                        id.with(("name", i)),
                        &shown,
                        false,
                        "l’en-tête de la colonne",
                        false,
                    ) {
                        out = Some(rebuilt(
                            &f.name,
                            Some(XlsxField {
                                name: Some(v),
                                ..entry.clone()
                            }),
                        ));
                    }
                }
                XlsxSource::Value | XlsxSource::Cell => {}
            }
        });
    }
    out
}

/// An API schema of the project, or none (`none` says what that means).
fn api_schema_or_none(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    text: &str,
    none: &str,
) -> Option<String> {
    let none = none.to_string();
    let mut options = vec![none.clone()];
    options.extend(
        app.project()
            .messages
            .iter()
            .filter(|m| m.kind == sb_model::MessageKind::Api)
            .map(|m| m.name.clone()),
    );
    let current = if text.trim().is_empty() {
        none.clone()
    } else {
        text.to_string()
    };
    super::assignments::pick(ui, id.with("api-schema"), &current, &options, f32::MAX)
        .map(|v| if v == none { String::new() } else { v })
}

/// The API schema the JSON answer of a call is read into, or none (the status is all that is used).
fn http_response(app: &mut App, ui: &mut Ui, id: egui::Id, text: &str) -> Option<String> {
    let none = "aucun : seul le statut est lu".to_string();
    let mut options = vec![none.clone()];
    options.extend(
        app.project()
            .messages
            .iter()
            .filter(|m| m.kind == sb_model::MessageKind::Api)
            .map(|m| m.name.clone()),
    );
    let current = if text.trim().is_empty() {
        none.clone()
    } else {
        text.to_string()
    };
    super::assignments::pick(ui, id.with("response"), &current, &options, f32::MAX)
        .map(|v| if v == none { String::new() } else { v })
}

/// The service of the project a call goes to, among those that answer HTTP; none: an external API.
fn http_service(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    caller: usize,
    text: &str,
) -> Option<String> {
    let none = "aucun : une API externe".to_string();
    let mut options = vec![none.clone()];
    options.extend(
        app.project()
            .services
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != caller && s.answers_http().is_some())
            .map(|(_, s)| s.name.clone()),
    );
    let current = if text.trim().is_empty() {
        none.clone()
    } else {
        text.to_string()
    };
    super::assignments::pick(ui, id.with("service"), &current, &options, f32::MAX)
        .map(|v| if v == none { String::new() } else { v })
}

// ---- assignments with no schema: names the flow chooses ----

fn assignments_of(text: &str) -> Vec<Assignment> {
    stepform::parse_assignments(text)
        .ok()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

fn assignments_text(list: &[Assignment]) -> String {
    stepform::assignments_to_text(&serde_json::to_value(list).unwrap_or_default())
}

/// A list of `name = value`, for what has no schema to say which names exist (the claims of a token, the data of a
/// real-time event).
fn pairs(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    noun: &str,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let mut list = assignments_of(text);
    let mut changed = false;
    let mut remove = None;
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, a) in list.clone().into_iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(v) = widgets::text_field_hint(ui, (id, "name", i), &a.field, 110.0, "nom")
                && !v.is_empty()
            {
                list[i].field = v;
                changed = true;
            }
            let edited = fill(ui, 32.0, |ui| {
                expr_editor(app, ui, (id, "value", i), None, false, Some(&a.value), vars)
            });
            if let Some(Some(e)) = edited {
                list[i].value = e;
                changed = true;
            }
            if icon_btn(ui, "trash", &format!("Retirer {}", a.field), true).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, &format!("+ Ajouter {noun}")).clicked() {
        let mut n = list.len() + 1;
        while list.iter().any(|a| a.field == format!("champ_{n}")) {
            n += 1;
        }
        list.push(Assignment {
            field: format!("champ_{n}"),
            value: expr_of(None),
        });
        changed = true;
    }
    changed.then(|| assignments_text(&list))
}

/// The columns of the table, each with the value an insert or an update gives it (or nothing).
fn column_values(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    table: &Table,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let mut list = assignments_of(text);
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = 6.0;
    for c in &table.columns {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let needed = !c.nullable && c.default.as_deref().is_none_or(|d| d.trim().is_empty());
            ui.add_sized(
                [110.0, 22.0],
                egui::Label::new(RichText::new(&c.name).font(mono(SM))).truncate(),
            )
            .on_hover_text(if needed {
                format!(
                    "{} : obligatoire pour un ajout (ni nul ni valeur par défaut)",
                    c.name
                )
            } else {
                c.name.clone()
            });
            let target = Field::new(&c.name, c.ty.field_type());
            let current = list
                .iter()
                .find(|a| a.field == c.name)
                .map(|a| a.value.clone());
            let edited = sql_expr_editor(
                app,
                ui,
                (id, "col", &c.name),
                Some(&target),
                true,
                current.as_ref(),
                vars,
                c.ty == sb_model::ColumnType::Timestamp,
            );
            if let Some(e) = edited {
                list.retain(|a| a.field != c.name);
                if let Some(value) = e {
                    list.push(Assignment {
                        field: c.name.clone(),
                        value,
                    });
                }
                changed = true;
            }
        });
    }
    changed.then(|| assignments_text(&list))
}

// ---- WHERE ----

pub(super) fn conditions(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    query: Option<&Query>,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let mut list = parse::<Vec<SqlCondition>>(text);
    let mut changed = false;
    let mut remove = None;
    let columns: Vec<String> = query.map(Query::choices).unwrap_or_default();
    let names = test_names();
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, c) in list.clone().into_iter().enumerate() {
        let column = query.and_then(|q| q.column(&c.column));
        // In a narrow column the value goes under the column and the operator.
        let narrow = ui.available_width() < 440.0;
        let target = column.map(|x| {
            let mut f = Field::new(&x.name, x.ty.field_type());
            match c.test {
                SqlTest::In => f.repeated = true,
                SqlTest::Contains | SqlTest::StartsWith => f.ty = sb_model::FieldType::String,
                _ => {}
            }
            f.optional = c.optional && !f.repeated;
            f
        });
        let mut value = |ui: &mut Ui, reserve: f32| -> Option<Expr> {
            let edited = fill(ui, reserve, |ui| {
                sql_expr_editor(
                    app,
                    ui,
                    (id, "value", i),
                    target.as_ref(),
                    false,
                    Some(&c.value),
                    vars,
                    column.is_some_and(|x| x.ty == sb_model::ColumnType::Timestamp),
                )
            });
            edited.flatten()
        };
        let mut new_value = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(v) =
                super::assignments::pick(ui, (id, "column", i), &c.column, &columns, 120.0)
            {
                list[i].column = v;
                changed = true;
            }
            if let Some(v) =
                super::assignments::pick(ui, (id, "op", i), &test_name(&c), &names, 110.0)
            {
                set_test(&mut list[i], &v);
                list[i].ignore_accents &= list[i].test.is_search();
                list[i].optional &= list[i].test.has_value();
                changed = true;
            }
            if !narrow && c.test.has_value() {
                new_value = value(ui, 32.0);
            }
            if icon_btn(ui, "trash", "Retirer la condition", true).clicked() {
                remove = Some(i);
            }
        });
        if narrow && c.test.has_value() {
            new_value = value(ui, 0.0);
        }
        if let Some(e) = new_value {
            list[i].value = e;
            changed = true;
        }
        if c.test.has_value() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if let Some(on) =
                    widgets::check(ui, c.optional, "seulement si la valeur est donnée")
                {
                    list[i].optional = on;
                    changed = true;
                }
                if c.test.is_search()
                    && let Some(on) = widgets::check(ui, c.ignore_accents, "sans les accents")
                {
                    list[i].ignore_accents = on;
                    changed = true;
                }
            });
        }
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter une condition").clicked()
        && let Some(first) = columns.first().cloned()
    {
        list.push(SqlCondition::new(
            first,
            CmpOp::Eq,
            Expr::Raw {
                code: String::new(),
            },
        ));
        changed = true;
    }
    changed.then(|| push(&list))
}

/// One row expected and none found: answer something else than the 404 of the table.
fn missing(app: &mut App, ui: &mut Ui, id: egui::Id, text: &str, vars: &[Var]) -> Option<String> {
    let current: Option<SqlMissing> = serde_json::from_str(text).ok().flatten();
    let mut out = None;
    let mut on = current.is_some();
    let r = ui.checkbox(
        &mut on,
        "si aucune ligne ne correspond, répondre autre chose que 404",
    );
    r.clone()
        .on_hover_text("Un jeton inconnu, expiré ou déjà utilisé, un compte qui n’existe pas…");
    if r.changed() {
        out = Some(if on {
            push(&Some(SqlMissing {
                status: 400,
                message: "invalid request".into(),
                code: None,
                params: vec![],
            }))
        } else {
            "null".into()
        });
    }
    if let Some(m) = current {
        let words = status_words();
        let now = STATUSES
            .iter()
            .find(|(c, _)| *c == m.status)
            .map_or(m.status.to_string(), |(c, w)| format!("{c} · {w}"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(v) = super::assignments::pick(ui, id.with("status"), &now, &words, 170.0) {
                let status = v
                    .split(' ')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(400);
                out = Some(push(&Some(SqlMissing {
                    status,
                    ..m.clone()
                })));
            }
            if let Some(v) = commit_entry(
                ui,
                id.with("message"),
                &m.message,
                false,
                "ce que le client reçoit",
                true,
            ) {
                out = Some(push(&Some(SqlMissing {
                    message: v,
                    ..m.clone()
                })));
            }
        });
        ui.label(RichText::new("Code d’erreur").size(11.0).color(FAINT));
        let code = m.code.clone().unwrap_or_default();
        if let Some(v) = commit_entry(
            ui,
            id.with("code"),
            &code,
            true,
            "ex. COMPTE_INTROUVABLE (facultatif)",
            true,
        ) {
            let v = v.trim().to_string();
            out = Some(push(&Some(SqlMissing {
                code: (!v.is_empty()).then_some(v),
                ..m.clone()
            })));
        }
        if let Some(why) = sb_model::error_code_problem(&code).filter(|_| !code.is_empty()) {
            ui.label(
                RichText::new(format!("E_ERROR_CODE : {why}"))
                    .size(11.0)
                    .color(Color32::from_rgb(0xe8, 0x6a, 0x6a)),
            );
        }
        if let Some(params) = refusal_params(app, ui, id.with("params"), &m.params, vars) {
            out = Some(push(&Some(SqlMissing {
                params,
                ..m.clone()
            })));
        }
    }
    out
}

/// The values an answer carries: its message quotes them by name.
fn refusal_params(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    params: &[Assignment],
    vars: &[Var],
) -> Option<Vec<Assignment>> {
    small(ui, "Valeurs jointes (le message les reprend par {nom})");
    let text = assignments_text(params);
    pairs(app, ui, id, "une valeur", &text, vars).map(|t| assignments_of(&t))
}

/// The constraints a write can break, each with its answer. The ones left out answer the 409 of every route.
#[allow(clippy::too_many_arguments)]
fn on_conflict(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    step: &Step,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let names: Vec<String> = {
        let p = app.project();
        let svc = p.services.get(service)?;
        let Step::Sql { op, table, .. } = step else {
            return None;
        };
        let known = svc.sql_constraints(*op, svc.table(table)?);
        known.into_iter().map(|c| c.name).collect()
    };
    let mut list = parse::<Vec<SqlOnConflict>>(text);
    let mut changed = false;
    let mut remove = None;
    let words = status_words();
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, a) in list.clone().into_iter().enumerate() {
        Frame::new()
            .fill(PANEL2)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    fill(ui, 32.0, |ui| {
                        let salt = (id, "constraint", i);
                        let picked =
                            super::assignments::pick(ui, salt, &a.constraint, &names, f32::MAX);
                        if let Some(v) = picked {
                            list[i].constraint = v;
                            changed = true;
                        }
                    });
                    let hint = format!("Supprimer la réponse de {}", a.constraint);
                    if icon_btn(ui, "trash", &hint, true).clicked() {
                        remove = Some(i);
                    }
                });
                let now = STATUSES
                    .iter()
                    .find(|(c, _)| *c == a.status)
                    .map_or(a.status.to_string(), |(c, w)| format!("{c} · {w}"));
                let picked =
                    super::assignments::pick(ui, (id, "status", i), &now, &words, f32::MAX);
                if let Some(status) = picked.and_then(|v| v.split(' ').next()?.parse().ok()) {
                    list[i].status = status;
                    changed = true;
                }
                if let Some(v) = commit_entry(
                    ui,
                    (id, "message", i),
                    &a.message,
                    false,
                    "ce que le client reçoit",
                    true,
                ) {
                    list[i].message = v;
                    changed = true;
                }
                let code = a.code.clone().unwrap_or_default();
                if let Some(v) = commit_entry(
                    ui,
                    (id, "code", i),
                    &code,
                    true,
                    "code d’erreur, ex. SKU_DEJA_UTILISE (facultatif)",
                    true,
                ) {
                    let v = v.trim().to_string();
                    list[i].code = (!v.is_empty()).then_some(v);
                    changed = true;
                }
                if let Some(why) = sb_model::error_code_problem(&code).filter(|_| !code.is_empty())
                {
                    ui.label(
                        RichText::new(format!("E_ERROR_CODE : {why}"))
                            .size(11.0)
                            .color(Color32::from_rgb(0xe8, 0x6a, 0x6a)),
                    );
                }
                let pid = id.with(("params", i));
                if let Some(params) = refusal_params(app, ui, pid, &a.params, vars) {
                    list[i].params = params;
                    changed = true;
                }
            });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    let free = names
        .iter()
        .find(|n| !list.iter().any(|a| a.constraint == **n));
    if names.is_empty() {
        small(ui, "Cette écriture ne peut violer aucune contrainte.");
    } else if let Some(name) = free
        && link(ui, "+ Ajouter une réponse").clicked()
    {
        list.push(SqlOnConflict {
            constraint: name.clone(),
            status: 409,
            message: "already used".into(),
            code: None,
            params: vec![],
        });
        changed = true;
    }
    small(
        ui,
        "Sans réponse ici, une route répond 409 (DEJA_UTILISE ou REFERENCE_EN_CONFLIT).",
    );
    changed.then(|| push(&list))
}

// ---- cookies ----

fn cookies(app: &mut App, ui: &mut Ui, id: egui::Id, text: &str, vars: &[Var]) -> Option<String> {
    let mut list = parse::<Vec<Cookie>>(text);
    let mut changed = false;
    let mut remove = None;
    let sites = ["lax".to_string(), "strict".to_string(), "none".to_string()];
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, c) in list.clone().into_iter().enumerate() {
        Frame::new()
            .fill(PANEL2)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    fill(ui, 32.0, |ui| {
                        if let Some(v) =
                            commit_entry(ui, (id, "name", i), &c.name, true, "nom du cookie", false)
                        {
                            list[i].name = v;
                            changed = true;
                        }
                    });
                    if icon_btn(
                        ui,
                        "trash",
                        &format!("Supprimer le cookie {}", c.name),
                        true,
                    )
                    .clicked()
                    {
                        remove = Some(i);
                    }
                });
                let text_target = Field::new("", sb_model::FieldType::String);
                if let Some(Some(e)) = expr_editor(
                    app,
                    ui,
                    (id, "value", i),
                    Some(&text_target),
                    false,
                    Some(&c.value),
                    vars,
                ) {
                    list[i].value = e;
                    changed = true;
                }
                ui.horizontal(|ui| {
                    if let Some(on) = widgets::check(ui, c.max_age_secs.is_some(), "expire après")
                    {
                        list[i].max_age_secs = on.then_some(900);
                        changed = true;
                    }
                    if let Some(secs) = c.max_age_secs {
                        if let Some(v) = widgets::number_field(
                            ui,
                            (id, "age", i),
                            i64::from(secs),
                            0,
                            31_536_000,
                        ) {
                            list[i].max_age_secs = Some(v as u32);
                            changed = true;
                        }
                        small(ui, "secondes");
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if let Some(on) = widgets::check(ui, c.http_only, "HttpOnly") {
                        list[i].http_only = on;
                        changed = true;
                    }
                    if let Some(on) = widgets::check(ui, c.secure, "Secure") {
                        list[i].secure = on;
                        changed = true;
                    }
                    small(ui, "SameSite");
                    let shown = match c.same_site {
                        SameSite::Lax => "lax",
                        SameSite::Strict => "strict",
                        SameSite::None => "none",
                    };
                    if let Some(v) =
                        super::assignments::pick(ui, (id, "site", i), shown, &sites, 90.0)
                    {
                        list[i].same_site = match v.as_str() {
                            "strict" => SameSite::Strict,
                            "none" => SameSite::None,
                            _ => SameSite::Lax,
                        };
                        changed = true;
                    }
                });
            });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter un cookie").clicked() {
        list.push(Cookie::new(
            "session",
            Expr::Literal {
                value: Value::String(String::new()),
            },
        ));
        changed = true;
    }
    changed.then(|| push(&list))
}

// ---- response headers ----

/// Free headers of the answer of a route: a name and a value read from the flow (a field, a literal...).
fn response_headers(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let mut list = parse::<Vec<ResponseHeader>>(text);
    let mut changed = false;
    let mut remove = None;
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, h) in list.clone().into_iter().enumerate() {
        Frame::new()
            .fill(PANEL2)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    fill(ui, 32.0, |ui| {
                        if let Some(v) = commit_entry(
                            ui,
                            (id, "hname", i),
                            &h.name,
                            true,
                            "nom de l'en-tête (Cache-Control…)",
                            false,
                        ) {
                            list[i].name = v;
                            changed = true;
                        }
                    });
                    if icon_btn(
                        ui,
                        "trash",
                        &format!("Supprimer l'en-tête {}", h.name),
                        true,
                    )
                    .clicked()
                    {
                        remove = Some(i);
                    }
                });
                let text_target = Field::new("", sb_model::FieldType::String);
                if let Some(Some(e)) = expr_editor(
                    app,
                    ui,
                    (id, "hvalue", i),
                    Some(&text_target),
                    false,
                    Some(&h.value),
                    vars,
                ) {
                    list[i].value = e;
                    changed = true;
                }
            });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter un en-tête").clicked() {
        list.push(ResponseHeader {
            name: "Cache-Control".into(),
            value: Expr::Literal {
                value: Value::String("no-store".into()),
            },
        });
        changed = true;
    }
    small(
        ui,
        "Les cookies, Content-Type, Retry-After et les en-têtes CORS sont posés ailleurs : ils sont refusés ici.",
    );
    changed.then(|| push(&list))
}

// ---- where the keys of a token come from ----

fn jwks_source(app: &mut App, ui: &mut Ui, id: egui::Id, text: &str) -> Option<String> {
    let current: JwksSource = serde_json::from_str(text).unwrap_or(JwksSource::Keys {
        key_envs: vec!["JWT_SIGNING_KEY".into()],
    });
    let kinds = [
        "les graines de ce service".to_string(),
        "le JWKS du service qui signe".to_string(),
        "un topic où les clés sont publiées".to_string(),
    ];
    let shown = match current {
        JwksSource::Keys { .. } => &kinds[0],
        JwksSource::Url { .. } => &kinds[1],
        JwksSource::Topic { .. } => &kinds[2],
    };
    // The topics a service publishes its keys on first, then the others (one that is fed from outside the project).
    let topics: Vec<String> = {
        let p = app.project();
        let published = |name: &str| {
            p.services
                .iter()
                .any(|s| s.jwks_publish.as_ref().is_some_and(|j| j.topic == name))
        };
        let (mut first, rest): (Vec<String>, Vec<String>) = p
            .topics
            .iter()
            .map(|t| t.name.clone())
            .partition(|name| published(name));
        first.extend(rest);
        first
    };
    let mut out = None;
    if let Some(v) = super::assignments::pick(ui, id.with("kind"), shown, &kinds, f32::MAX) {
        out = Some(push(&if v == kinds[2] {
            JwksSource::Topic {
                topic: topics.first().cloned().unwrap_or_default(),
            }
        } else if v == kinds[1] {
            JwksSource::Url {
                url_env: "AUTH_JWKS_URL".into(),
            }
        } else {
            JwksSource::Keys {
                key_envs: vec!["JWT_SIGNING_KEY".into()],
            }
        }));
    }
    match current {
        JwksSource::Topic { topic } => {
            ui.horizontal(|ui| {
                small(ui, "Topic");
                if let Some(v) =
                    super::assignments::pick(ui, id.with("topic"), &topic, &topics, f32::MAX)
                {
                    out = Some(push(&JwksSource::Topic { topic: v }));
                }
            });
            small(
                ui,
                "Lu depuis son début au démarrage, puis gardé en mémoire : aucun appel pour vérifier un jeton.",
            );
        }
        JwksSource::Url { url_env } => {
            ui.horizontal(|ui| {
                small(ui, "URL dans");
                if let Some(v) = commit_entry(ui, id.with("url"), &url_env, true, "", false) {
                    out = Some(push(&JwksSource::Url { url_env: v }));
                }
            });
        }
        JwksSource::Keys { key_envs } => {
            let mut list = key_envs;
            let mut changed = false;
            let mut remove = None;
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, value) in list.clone().into_iter().enumerate() {
                ui.horizontal(|ui| {
                    let reserve = if list.len() > 1 { 32.0 } else { 0.0 };
                    fill(ui, reserve, |ui| {
                        if let Some(v) = commit_entry(ui, (id, "seed", i), &value, true, "", false)
                        {
                            list[i] = v;
                            changed = true;
                        }
                    });
                    if list.len() > 1 && icon_btn(ui, "trash", "Retirer la graine", true).clicked()
                    {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                list.remove(i);
                changed = true;
            }
            if link(ui, "+ Ajouter une graine").clicked() {
                let n = list.len() + 1;
                list.push(format!("JWT_SIGNING_KEY_{n}"));
                changed = true;
            }
            if changed {
                out = Some(push(&JwksSource::Keys { key_envs: list }));
            }
        }
    }
    out
}

// ---- tables, columns and joins of a read ----

/// The tables a select reads (the step's, then the joined ones), to pick columns by name.
pub(super) struct Query {
    pub(super) base: String,
    pub(super) tables: Vec<Table>,
}

impl Query {
    fn of(app: &App, service: usize, step: &Value) -> Option<Query> {
        let base = step["table"].as_str()?.to_string();
        let joins: Vec<SqlJoin> = serde_json::from_value(step["joins"].clone()).unwrap_or_default();
        let p = app.project();
        let svc = p.services.get(service)?;
        let mut tables = vec![svc.table(&base)?.clone()];
        for j in &joins {
            if let Some(t) = svc.table(&j.table) {
                tables.push(t.clone());
            }
        }
        Some(Query { base, tables })
    }

    /// The query of a list or of a number read from another table: that table, then the ones joined to it.
    pub(super) fn for_table(
        app: &App,
        service: usize,
        table: &str,
        joins: &[SqlJoin],
    ) -> Option<Query> {
        Query::of(
            app,
            service,
            &serde_json::json!({ "table": table, "joins": joins }),
        )
    }

    fn column(&self, name: &str) -> Option<&Column> {
        let (t, c) = name.split_once('.').unwrap_or((&self.base, name));
        self.tables.iter().find(|x| x.name == t)?.column(c)
    }

    /// Every column, as the step writes it: bare for the table of the step, `table.column` for a joined one.
    pub(super) fn choices(&self) -> Vec<String> {
        self.choices_of(self.tables.len())
    }

    /// The columns of the first `n` tables.
    fn choices_of(&self, n: usize) -> Vec<String> {
        self.tables
            .iter()
            .take(n)
            .flat_map(|t| {
                t.columns.iter().map(|c| {
                    if t.name == self.base {
                        c.name.clone()
                    } else {
                        format!("{}.{}", t.name, c.name)
                    }
                })
            })
            .collect()
    }
}

/// The fragment an `include` step plays, picked among those of the service and the shared ones of the project (in a
/// shared fragment, `service` is no service: the shared ones only).
fn fragment_pick(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    text: &str,
) -> Option<String> {
    let p = app.project();
    let svc = p.services.get(service);
    let names = p.fragment_names(svc);
    let label = |name: &str, shared: bool| {
        if shared {
            format!("{name}  ·  partagé")
        } else {
            name.to_string()
        }
    };
    let current = names.iter().find(|(n, _)| *n == text);
    let mut picked = None;
    egui::ComboBox::from_id_salt(id.with("fragment"))
        .selected_text(match current {
            Some((n, shared)) => label(n, *shared),
            None if text.is_empty() => "—".to_string(),
            None => format!("{text}  ·  introuvable"),
        })
        .width(ui.available_width().max(30.0))
        .truncate()
        .show_ui(ui, |ui| {
            for (n, shared) in &names {
                if ui.selectable_label(*n == text, label(n, *shared)).clicked() && *n != text {
                    picked = Some(n.to_string());
                }
            }
        });
    if names.is_empty() {
        small(
            ui,
            if svc.is_some() {
                "Aucun fragment : créez-en un dans le service (Fragments d’étapes) ou, pour tous les services, dans le panneau du projet (Fragments partagés)."
            } else {
                "Aucun autre fragment partagé."
            },
        );
    }
    picked
}

fn table_pick(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    text: &str,
) -> Option<String> {
    let names: Vec<String> = app
        .project()
        .services
        .get(service)
        .map(|s| s.tables.iter().map(|t| t.name.clone()).collect())
        .unwrap_or_default();
    if names.is_empty() {
        small(
            ui,
            "Ce service n’a pas encore de table : créez-en une dans la vue Tables.",
        );
    }
    super::assignments::pick(ui, id.with("table"), text, &names, f32::MAX)
}

/// The columns to read, ticked table by table (the joined ones are prefixed by their table).
pub(super) fn columns_ticks(ui: &mut Ui, q: &Query, text: &str) -> Option<String> {
    let now: Vec<String> = text
        .split(',')
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();
    let mut out = None;
    for (n, t) in q.tables.iter().enumerate() {
        if q.tables.len() > 1 {
            small(ui, &t.name);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for c in &t.columns {
                let key = if n == 0 {
                    c.name.clone()
                } else {
                    format!("{}.{}", t.name, c.name)
                };
                if let Some(on) = widgets::check(ui, now.contains(&key), &c.name) {
                    // Kept in the order of the tables, so that the row does not shuffle as boxes are ticked.
                    let mut next = now.clone();
                    next.retain(|x| *x != key);
                    if on {
                        next.push(key);
                    }
                    let order = q.choices();
                    next.sort_by_key(|x| order.iter().position(|o| o == x).unwrap_or(usize::MAX));
                    out = Some(next.join(", "));
                }
            }
        });
    }
    out
}

/// The name each ticked column gives to its field in the row, when it is not the column's own name.
pub(super) fn column_as(ui: &mut Ui, id: egui::Id, step: &Value, text: &str) -> Option<String> {
    let map: std::collections::BTreeMap<String, String> = parse(text);
    let ticked: Vec<String> = serde_json::from_value(step["columns"].clone()).unwrap_or_default();
    if ticked.is_empty() {
        small(ui, "cochez d’abord des colonnes");
        return None;
    }
    let mut out = None;
    for c in &ticked {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(c).size(12.0));
            let now = map.get(c).map_or("", String::as_str);
            if let Some(v) = commit_entry(ui, id.with(("as", c)), now, true, "nom du champ", true) {
                let mut next = map.clone();
                if v.trim().is_empty() {
                    next.remove(c);
                } else {
                    next.insert(c.clone(), v.trim().to_string());
                }
                out = Some(push(&next));
            }
        });
    }
    out
}

fn order_pick(ui: &mut Ui, id: egui::Id, choices: &[String], text: &str) -> Option<String> {
    let none = "aucun tri".to_string();
    let mut options = vec![none.clone()];
    options.extend_from_slice(choices);
    let current = if text.trim().is_empty() {
        none.clone()
    } else {
        text.to_string()
    };
    super::assignments::pick(ui, id.with("order"), &current, &options, f32::MAX)
        .map(|v| if v == none { String::new() } else { v })
}

/// The foreign keys that link a table to the ones before it, as join conditions: a key of the joined table that points at
/// one of them, or a key of one of them that points at the joined table.
fn foreign_key_pairs(q: &Query, before: usize, joined: &Table) -> Vec<(String, Vec<SqlJoinOn>)> {
    let name_of = |t: &Table, c: &str| {
        if t.name == q.base {
            c.to_string()
        } else {
            format!("{}.{c}", t.name)
        }
    };
    let mut out = vec![];
    for earlier in q.tables.iter().take(before) {
        for fk in &joined.foreign_keys {
            if fk.ref_table == earlier.name {
                out.push((
                    format!(
                        "{}({}) → {}({})",
                        joined.name,
                        fk.columns.join(", "),
                        earlier.name,
                        fk.ref_columns.join(", ")
                    ),
                    fk.columns
                        .iter()
                        .zip(&fk.ref_columns)
                        .map(|(own, theirs)| SqlJoinOn {
                            column: name_of(earlier, theirs),
                            ref_column: own.clone(),
                        })
                        .collect(),
                ));
            }
        }
        for fk in &earlier.foreign_keys {
            if fk.ref_table == joined.name {
                out.push((
                    format!(
                        "{}({}) → {}({})",
                        earlier.name,
                        fk.columns.join(", "),
                        joined.name,
                        fk.ref_columns.join(", ")
                    ),
                    fk.columns
                        .iter()
                        .zip(&fk.ref_columns)
                        .map(|(own, theirs)| SqlJoinOn {
                            column: name_of(earlier, own),
                            ref_column: theirs.clone(),
                        })
                        .collect(),
                ));
            }
        }
    }
    out
}

/// The tables joined to the one of the step, each matched along a foreign key (picked in a list) or by pairs of columns.
pub(super) fn joins(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    q: &Query,
    text: &str,
) -> Option<String> {
    let mut list = parse::<Vec<SqlJoin>>(text);
    let all: Vec<Table> = app
        .project()
        .services
        .get(service)
        .map(|s| s.tables.clone())
        .unwrap_or_default();
    let kinds = ["interne".to_string(), "à gauche".to_string()];
    let mut changed = false;
    let mut remove = None;
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, j) in list.clone().into_iter().enumerate() {
        Frame::new()
            .fill(PANEL2)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(10)
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let now = if j.kind == SqlJoinKind::Left {
                        &kinds[1]
                    } else {
                        &kinds[0]
                    };
                    if let Some(v) =
                        super::assignments::pick(ui, (id, "kind", i), now, &kinds, 90.0)
                    {
                        list[i].kind = if v == kinds[1] {
                            SqlJoinKind::Left
                        } else {
                            SqlJoinKind::Inner
                        };
                        changed = true;
                    }
                    let others: Vec<String> = all
                        .iter()
                        .filter(|t| {
                            t.name != q.base
                                && (t.name == j.table
                                    || !list.iter().any(|other| other.table == t.name))
                        })
                        .map(|t| t.name.clone())
                        .collect();
                    if let Some(v) =
                        super::assignments::pick(ui, (id, "table", i), &j.table, &others, 160.0)
                    {
                        // A new table: the first foreign key that links it gives the conditions.
                        list[i].on = all
                            .iter()
                            .find(|t| t.name == v)
                            .and_then(|t| foreign_key_pairs(q, i + 1, t).into_iter().next())
                            .map(|(_, on)| on)
                            .unwrap_or_default();
                        list[i].table = v;
                        changed = true;
                    }
                    if icon_btn(ui, "trash", "Retirer la jointure", true).clicked() {
                        remove = Some(i);
                    }
                });
                let jt = all.iter().find(|t| t.name == j.table);
                let left_choices = q.choices_of(i + 1);
                let right_choices: Vec<String> = jt
                    .map(|t| t.columns.iter().map(|c| c.name.clone()).collect())
                    .unwrap_or_default();
                let mut drop_pair = None;
                for (k, on) in j.on.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if let Some(v) = super::assignments::pick(
                            ui,
                            (id, "on-l", i, k),
                            &on.column,
                            &left_choices,
                            140.0,
                        ) {
                            list[i].on[k].column = v;
                            changed = true;
                        }
                        ui.label("=");
                        if let Some(v) = super::assignments::pick(
                            ui,
                            (id, "on-r", i, k),
                            &format!("{}.{}", j.table, on.ref_column),
                            &right_choices
                                .iter()
                                .map(|c| format!("{}.{c}", j.table))
                                .collect::<Vec<_>>(),
                            140.0,
                        ) {
                            list[i].on[k].ref_column =
                                v.split_once('.').map(|(_, c)| c.to_string()).unwrap_or(v);
                            changed = true;
                        }
                        if icon_btn(ui, "trash", "Retirer cette paire", true).clicked() {
                            drop_pair = Some(k);
                        }
                    });
                }
                if let Some(k) = drop_pair {
                    list[i].on.remove(k);
                    changed = true;
                }
                let fks = jt
                    .map(|t| foreign_key_pairs(q, i + 1, t))
                    .unwrap_or_default();
                if !fks.is_empty() {
                    let labels: Vec<String> = fks.iter().map(|(l, _)| l.clone()).collect();
                    ui.horizontal(|ui| {
                        small(ui, "d’après la clé étrangère");
                        if let Some(v) =
                            super::assignments::pick(ui, (id, "fk", i), "choisir…", &labels, 260.0)
                            && let Some((_, on)) = fks.iter().find(|(l, _)| *l == v)
                        {
                            list[i].on = on.clone();
                            changed = true;
                        }
                    });
                }
                if link(ui, "+ Ajouter une paire de colonnes").clicked()
                    && let (Some(l), Some(r)) = (left_choices.first(), right_choices.first())
                {
                    list[i].on.push(SqlJoinOn {
                        column: l.clone(),
                        ref_column: r.clone(),
                    });
                    changed = true;
                }
            });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, "+ Joindre une table").clicked()
        && let Some(t) = all
            .iter()
            .find(|t| t.name != q.base && !list.iter().any(|j| j.table == t.name))
    {
        let on = foreign_key_pairs(q, q.tables.len(), t)
            .into_iter()
            .next()
            .map(|(_, on)| on)
            .unwrap_or_default();
        list.push(SqlJoin {
            kind: SqlJoinKind::Inner,
            table: t.name.clone(),
            alias: None,
            on,
        });
        changed = true;
    }
    changed.then(|| push(&list))
}

/// The sort keys after the first one.
pub(super) fn then_by(ui: &mut Ui, id: egui::Id, choices: &[String], text: &str) -> Option<String> {
    let mut list = parse::<Vec<SqlSort>>(text);
    let mut changed = false;
    let mut remove = None;
    for (i, k) in list.clone().into_iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some(v) = super::assignments::pick(ui, (id, "col", i), &k.column, choices, 160.0)
            {
                list[i].column = v;
                changed = true;
            }
            if let Some(on) = widgets::check(ui, k.descending, "décroissant") {
                list[i].descending = on;
                changed = true;
            }
            if icon_btn(ui, "trash", "Retirer ce tri", true).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter un tri").clicked()
        && let Some(first) = choices.first()
    {
        list.push(SqlSort {
            column: first.clone(),
            descending: false,
        });
        changed = true;
    }
    changed.then(|| push(&list))
}

/// The sorts a request picks among: the text that names one, the names with what each sorts on, and the direction.
fn order_from(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    columns: &[String],
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let current: Option<SqlOrderFrom> = serde_json::from_str(text).ok().flatten();
    let mut on = current.is_some();
    if ui
        .checkbox(&mut on, "la requête choisit le tri dans une liste")
        .on_hover_text("Sans choix de sa part, les lignes suivent le tri du bloc.")
        .changed()
    {
        return Some(if on {
            push(&SqlOrderFrom {
                key: expr_of(None),
                choices: columns
                    .first()
                    .map(|c| (c.replace('.', "_"), c.clone()))
                    .into_iter()
                    .collect(),
                descending: None,
            })
        } else {
            "null".into()
        });
    }
    let mut from = current?;
    let mut changed = false;
    let mut optional = Field::new("sort", sb_model::FieldType::String);
    optional.optional = true;
    ui.horizontal(|ui| {
        small(ui, "Nom du tri");
        let edited = fill(ui, 0.0, |ui| {
            let id = (id, "key");
            expr_editor(app, ui, id, Some(&optional), false, Some(&from.key), vars)
        });
        if let Some(e) = edited.flatten() {
            from.key = e;
            changed = true;
        }
    });
    for (i, (name, column)) in from.choices.clone().into_iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(v) = widgets::text_field_hint(ui, (id, "name", i), &name, 110.0, "nom")
                && !v.is_empty()
                && !from.choices.contains_key(&v)
            {
                from.choices.remove(&name);
                from.choices.insert(v, column.clone());
                changed = true;
            }
            if let Some(v) = super::assignments::pick(ui, (id, "sorts", i), &column, columns, 160.0)
            {
                from.choices.insert(name.clone(), v);
                changed = true;
            }
            if icon_btn(ui, "trash", "Retirer ce tri", true).clicked() {
                from.choices.remove(&name);
                changed = true;
            }
        });
    }
    if link(ui, "+ Ajouter un tri").clicked()
        && let Some(first) = columns.first()
    {
        let free = columns
            .iter()
            .find(|c| !from.choices.values().any(|v| v == *c))
            .unwrap_or(first);
        let mut name = free.replace('.', "_");
        while from.choices.contains_key(&name) {
            name.push('_');
        }
        from.choices.insert(name, free.clone());
        changed = true;
    }
    ui.horizontal(|ui| {
        small(ui, "Décroissant si");
        let mut flag = Field::new("descending", sb_model::FieldType::Bool);
        flag.optional = true;
        let edited = fill(ui, 0.0, |ui| {
            let id = (id, "down");
            let now = from.descending.as_ref();
            expr_editor(app, ui, id, Some(&flag), true, now, vars)
        });
        if let Some(e) = edited {
            from.descending = e;
            changed = true;
        }
    });
    changed.then(|| push(&from))
}

/// The cursor: the value of each sort key for the row after which the page starts.
fn cursor(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    q: &Query,
    step: &Value,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let mut keys: Vec<String> = step["orderBy"]
        .as_str()
        .map(String::from)
        .into_iter()
        .collect();
    if let Ok(more) = serde_json::from_value::<Vec<SqlSort>>(step["thenBy"].clone()) {
        keys.extend(more.into_iter().map(|k| k.column));
    }
    if keys.is_empty() {
        small(
            ui,
            "Choisissez d’abord un tri : le curseur a une valeur par clé de tri.",
        );
        return None;
    }
    let mut list = parse::<Vec<Expr>>(text);
    list.resize(keys.len(), Expr::Literal { value: Value::Null });
    let mut changed = false;
    for (i, key) in keys.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_sized(
                [110.0, 22.0],
                egui::Label::new(RichText::new(key).font(mono(SM))).truncate(),
            );
            let mut target = q
                .column(key)
                .map(|x| Field::new(&x.name, x.ty.field_type()));
            if let Some(t) = target.as_mut() {
                t.optional = true;
            }
            let edited = fill(ui, 0.0, |ui| {
                sql_expr_editor(
                    app,
                    ui,
                    (id, "cursor", i),
                    target.as_ref(),
                    false,
                    Some(&list[i]),
                    vars,
                    false,
                )
            });
            if let Some(e) = edited.flatten() {
                list[i] = e;
                changed = true;
            }
        });
    }
    small(
        ui,
        "Un champ de la requête absent (optionnel) donne la première page.",
    );
    changed.then(|| push(&list))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the `sb` commands can set in a step, the window can too: no field that holds a structure is left without
    /// widgets.
    #[test]
    fn every_structured_field_of_a_step_has_an_editor() {
        let mut missing = vec![];
        for kind in stepform::kinds() {
            for spec in stepform::specs(&kind) {
                if matches!(spec.kind, Kind::Json)
                    && !has_editor(&kind, &spec.key, &spec.kind, true)
                {
                    missing.push(format!("{kind}.{}", spec.key));
                }
            }
        }
        assert!(missing.is_empty(), "no editor for {missing:?}");
    }
}
